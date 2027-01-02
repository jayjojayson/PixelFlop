//! Vergleicht die Grafikkarte mit dem Prozessor. Ohne geeignete Grafikkarte wird übersprungen.

use egui_kittest::Harness;
use pixelflop::app::App;
use pixelflop::settings::Settings;
use pixelflop_core::adjust::*;
use pixelflop_core::blend::BlendMode;
use pixelflop_core::buffer::*;
use pixelflop_core::color::{self, Intent, Mode};
use pixelflop_core::compose::{Accelerator, Compositor};
use pixelflop_core::document::*;
use std::sync::Arc;

const W: u32 = 1100;
const H: u32 = 800;

fn gpu() -> Option<Arc<pixelflop::gpu::Gpu>> {
    static DIR: std::sync::Once = std::sync::Once::new();
    DIR.call_once(|| pixelflop::settings::use_home(std::env::temp_dir().join(format!("pixelflop-gpu-{}", std::process::id()))));
    let h: Harness<'_, App> = Harness::builder().wgpu().build_eframe(|cc| {
        let mut a = App::new(&cc.egui_ctx, Settings::default());
        a.use_gpu(cc.wgpu_render_state.as_ref());
        a
    });
    let g = h.state().gpu.clone();
    if g.is_none() {
        println!("Keine geeignete Grafikkarte, übersprungen.");
    }
    g
}
/// Buntes Bild mit Verläufen, harten Kanten und wechselnder Deckkraft.
fn picture(w: u32, h: u32, seed: u32, clear: bool) -> PixelBuf {
    let mut b = PixelBuf::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let n = (x / 7 * 31 + y / 5 * 17 + seed * 101).wrapping_mul(2_654_435_761) >> 24;
            let a = if clear { (x * 255 / w + n / 4).min(255) } else { 255 };
            let c = [(x * 255 / w) as u8, (y * 255 / h) as u8, n as u8, a as u8];
            b.set(x as i32, y as i32, if seed % 2 == 1 { [c[2], c[0], c[1], c[3]] } else { c });
        }
    }
    b
}
fn mask() -> LayerMask {
    let mut m = Mask::new(500, 400, 0);
    for y in 0..400 {
        for x in 0..500 {
            m.set(x, y, ((x + y) % 256) as u8);
        }
    }
    LayerMask { x: 180, y: 160, outside: 200, enabled: true, linked: true, data: Arc::new(m) }
}
fn base() -> Document {
    let mut d = Document::new(W, H, 72.0, None, "Leer");
    d.layers = vec![Layer::raster("Grund", picture(W, H, 0, false), 0, 0), Layer::raster("Halb", picture(700, 600, 3, true), -40, 300)];
    d
}
/// Anteil der Bildpunkte, die um mehr als `tol` Tonstufen abweichen, und größte Abweichung.
fn compare(name: &str, d: &Document, g: &Arc<pixelflop::gpu::Gpu>, region: IRect) -> (f64, f32) {
    let fast = Compositor::with(Some(g.clone() as Arc<dyn Accelerator>));
    let a = Compositor::default().render(d, region);
    let before = g.runs();
    let b = fast.preview(d, region);
    assert_eq!(g.runs(), before + 1, "{name}: nicht auf der Grafikkarte gerechnet");
    assert_eq!((a.w, a.h, a.depth(), a.k.is_some()), (b.w, b.h, b.depth(), b.k.is_some()), "{name}");
    let (mut bad, mut max) = (0u64, 0f32);
    for y in 0..a.h as i32 {
        for x in 0..a.w as i32 {
            let (p, q) = (a.px(x, y), b.px(x, y));
            let k = p[3].min(q[3]) / 255.0;
            let mut e = (p[3] - q[3]).abs();
            (0..3).for_each(|i| e = e.max((p[i] - q[i]).abs() * k));
            e = e.max((a.black(x, y) - b.black(x, y)).abs() * k);
            max = max.max(e);
            bad += u64::from(e > 1.01);
        }
    }
    (bad as f64 / (a.w as f64 * a.h as f64), max)
}
fn check(name: &str, d: &Document, g: &Arc<pixelflop::gpu::Gpu>, share: f64) {
    let (bad, max) = compare(name, d, g, d.rect());
    println!("{name}: größte Abweichung {max:.2}, Anteil über 1: {bad:.6}");
    assert!(bad <= share, "{name}: {:.4} % weichen ab, bis zu {max}", bad * 100.0);
}
fn into(mut d: Document, mode: Mode, depth: u8) -> Document {
    d.set_depth(depth);
    if mode != Mode::Rgb {
        d.convert_profile(color::default_for(mode), Intent::Relative);
    }
    d
}

/// Modi mit Sprungstellen kippen bei Gleichstand durch Rundung im letzten Bit.
fn jumps(m: BlendMode) -> bool {
    use BlendMode::*;
    matches!(m, HardMix | DarkerColor | LighterColor | Hue | Saturation | Divide | ColorBurn | ColorDodge | VividLight)
}

#[test]
fn every_blend_mode_matches_the_processor() {
    let Some(g) = gpu() else { return };
    for (mode, depth) in [(Mode::Rgb, 8), (Mode::Rgb, 16), (Mode::Cmyk, 8), (Mode::Lab, 16), (Mode::Gray, 8)] {
        for m in BlendMode::ALL.iter().filter(|m| **m != BlendMode::PassThrough) {
            let mut d = base();
            let mut l = Layer::raster("Oben", picture(900, 700, 1, true), 90, 60);
            (l.blend, l.opacity, l.fill, l.mask) = (*m, 0.8, 0.9, Some(mask()));
            d.layers.push(l);
            check(&format!("{mode:?} {depth} {m:?}"), &into(d, mode, depth), &g, if jumps(*m) { 0.004 } else { 0.0 });
        }
    }
}

fn adjustments() -> Vec<Adjustment> {
    use Adjustment::*;
    let mut sel = [[0.0; 4]; 9];
    for (i, r) in sel.iter_mut().enumerate() {
        *r = [i as f32 * 9.0 - 30.0, 25.0, -40.0, 12.0];
    }
    let hue = [[20.0, 15.0, -5.0], [40.0, -30.0, 10.0], [0.0; 3], [-25.0, 40.0, -10.0], [0.0; 3], [60.0, 10.0, 0.0], [0.0, -80.0, 20.0]];
    let n = 5;
    let cube = (0..n * n * n).map(|i| [(i / (n * n)) as f32 / 4.0, (i % n) as f32 / 4.0, 1.0 - (i / n % n) as f32 / 4.0]).collect();
    let mut v = vec![
        BrightnessContrast { brightness: 30.0, contrast: 40.0 },
        Exposure { exposure: 0.7, offset: 0.02, gamma: 1.2 },
        Vibrance { vibrance: 60.0, saturation: -20.0 },
        HueSaturation { ranges: hue, colorize: false },
        HueSaturation { ranges: hue, colorize: true },
        ColorBalance { tones: [[30.0, -20.0, 10.0], [-15.0, 25.0, 40.0], [10.0, 0.0, -35.0]], preserve_luminosity: true },
        BlackWhite { weights: [40.0, 60.0, 40.0, 60.0, 20.0, 80.0], tint: None },
        BlackWhite { weights: [10.0, 90.0, 40.0, 120.0, -20.0, 80.0], tint: Some([200, 150, 90]) },
        PhotoFilter { color: [236, 138, 0], density: 45.0, preserve_luminosity: true },
        ChannelMixer { rows: [[70.0, 20.0, 10.0, 5.0], [0.0, 100.0, -10.0, 0.0], [30.0, 0.0, 60.0, -5.0]], monochrome: false },
        ChannelMixer { rows: [[40.0, 40.0, 20.0, 0.0]; 3], monochrome: true },
        SelectiveColor { ranges: sel, absolute: false },
        SelectiveColor { ranges: sel, absolute: true },
        ColorLookup(Some(Arc::new(Lut3D { name: "Probe".into(), size: n, data: cube }))),
    ];
    v.extend(Adjustment::catalog().into_iter().filter(|a| matches!(a, Invert | Posterize { .. } | Threshold { .. } | GradientMap { .. } | ColorLookup(None))));
    v
}

#[test]
fn every_adjustment_matches_the_processor() {
    let Some(g) = gpu() else { return };
    for (mode, depth) in [(Mode::Rgb, 8), (Mode::Rgb, 32), (Mode::Cmyk, 16), (Mode::Lab, 8), (Mode::Gray, 16)] {
        for (i, a) in adjustments().into_iter().enumerate() {
            let mut d = base();
            let name = format!("{mode:?} {depth} Korrektur {i} {}", format!("{a:?}").split([' ', '(']).next().unwrap());
            let mut l = Layer::new("Korrektur", LayerKind::Adjustment(a));
            (l.opacity, l.mask) = (0.85, Some(mask()));
            if i % 3 == 2 {
                l.blend = BlendMode::SoftLight;
            }
            d.layers.push(l);
            check(&name, &into(d, mode, depth), &g, 0.004);
        }
    }
}

/// Gruppen, Schnittmasken, Zeichenfläche, Füllungen und Ebenenstile in einem Bild.
fn nested() -> Document {
    let mut d = base();
    let mut inner = Layer::raster("Innen", picture(500, 500, 5, true), 250, 150);
    inner.blend = BlendMode::Multiply;
    let mut st = LayerStyle::default();
    (st.drop_shadow.on, st.outer_glow.on, st.stroke.on, st.inner_shadow.on) = (true, true, true, true);
    inner.style = Some(Box::new(st));
    let mut clip = Layer::raster("Beschnitten", picture(400, 300, 7, true), 300, 250);
    (clip.clip, clip.opacity, clip.blend) = (true, 0.7, BlendMode::Screen);
    let mut tone = Layer::new("Tonwert", LayerKind::Adjustment(Adjustment::Invert));
    (tone.clip, tone.opacity) = (true, 0.5);
    let grad = GradientSpec { kind: GradientKind::Radial, stops: vec![GradientStop { pos: 0.0, color: [255, 80, 0, 255] }, GradientStop { pos: 1.0, color: [0, 40, 200, 60] }], reverse: false, dither: false };
    let mut fill = Layer::new("Verlauf", LayerKind::Fill(FillSpec::Gradient { gradient: grad, angle: 30.0, scale: 100.0 }));
    (fill.opacity, fill.mask, fill.blend) = (0.6, Some(mask()), BlendMode::Overlay);
    let mut through = Layer::new("Hindurch", LayerKind::Group { children: vec![inner, clip, tone, fill], open: true });
    (through.opacity, through.mask) = (0.75, Some(mask()));
    let mut solid = Layer::new("Farbe", LayerKind::Fill(FillSpec::Solid([40, 200, 120, 180])));
    solid.mask = Some(mask());
    let mut iso = Layer::new("Eigen", LayerKind::Group { children: vec![Layer::raster("A", picture(300, 300, 2, true), 600, 60), solid], open: true });
    (iso.blend, iso.opacity) = (BlendMode::HardLight, 0.9);
    let mut board = Layer::new("Fläche", LayerKind::Group { children: vec![Layer::raster("B", picture(400, 400, 9, true), 700, 450)], open: true });
    board.board = Some(Board { rect: IRect::new(750, 500, 1000, 760), color: Some([250, 240, 220, 255]) });
    d.layers.extend([through, iso, board]);
    d
}

#[test]
fn groups_clips_styles_and_fills_match_the_processor() {
    let Some(g) = gpu() else { return };
    for (mode, depth) in [(Mode::Rgb, 8), (Mode::Rgb, 16), (Mode::Rgb, 32), (Mode::Cmyk, 8), (Mode::Cmyk, 16), (Mode::Lab, 16), (Mode::Gray, 8)] {
        let d = into(nested(), mode, depth);
        check(&format!("Verschachtelt {mode:?} {depth}"), &d, &g, 0.0005);
        // Ein Ausschnitt quer über das Kachelraster ergibt dasselbe.
        let (bad, max) = compare("Ausschnitt", &d, &g, IRect::new(333, 77, 1090, 741));
        assert!(bad <= 0.0005, "Ausschnitt {mode:?} {depth}: {bad} {max}");
    }
}

#[test]
fn edits_reach_the_graphics_card() {
    let Some(g) = gpu() else { return };
    let mut d = nested();
    check("vorher", &d, &g, 0.0005);
    // Pixel an Ort und Stelle ändern, ohne neuen Speicherbereich.
    let p = Arc::make_mut(&mut d.layers[0].pixels);
    (0..300).for_each(|i| p.set(i, i, [255, 0, 255, 255]));
    check("nach Strich", &d, &g, 0.0005);
    d.layers[1].x += 37;
    check("nach Verschieben", &d, &g, 0.0005);
    if let LayerKind::Group { children, .. } = &mut d.layers[2].kind {
        let m = children[3].mask.as_mut().unwrap();
        Arc::make_mut(&mut m.data).data.fill(30);
        children[3].kind = LayerKind::Fill(FillSpec::Pattern { kind: 0, a: [255, 0, 0, 255], b: [0, 0, 255, 128], size: 24.0 });
    }
    check("nach Maske und Füllung", &d, &g, 0.0005);
}

/// Aufruf: `cargo test --release -p pixelflop --test gpu -- --ignored --nocapture`
#[test]
#[ignore]
fn timing_graphics_card() {
    let Some(g) = gpu() else { return };
    println!("{}", g.name);
    for (mode, depth) in [(Mode::Rgb, 8), (Mode::Rgb, 16), (Mode::Cmyk, 16), (Mode::Lab, 16)] {
        let mut d = Document::new(6000, 4000, 72.0, None, "Leer");
        d.layers = vec![Layer::raster("Grund", picture(6000, 4000, 0, false), 0, 0)];
        for i in 0..6 {
            let mut l = Layer::raster("E", picture(4000, 3000, i + 1, true), 300 * i as i32, 150 * i as i32);
            l.blend = [BlendMode::Multiply, BlendMode::SoftLight, BlendMode::Luminosity][i as usize % 3];
            d.layers.push(l);
        }
        d.layers.push(Layer::new("K", LayerKind::Adjustment(Adjustment::Vibrance { vibrance: 40.0, saturation: 10.0 })));
        let d = into(d, mode, depth);
        let cpu = Compositor::default();
        let fast = Compositor::with(Some(g.clone() as Arc<dyn Accelerator>));
        let ms = |f: &dyn Fn() -> PixelBuf| {
            let t = std::time::Instant::now();
            let _ = f();
            t.elapsed().as_secs_f64() * 1000.0
        };
        for (n, r) in [("ganzes Bild", d.rect()), ("Kachel 512", IRect::new(1024, 1024, 1536, 1536)), ("Fenster", IRect::new(1024, 1024, 3072, 2560))] {
            cpu.render(&d, r);
            let c = ms(&|| cpu.render(&d, r));
            let before = g.runs();
            let first = ms(&|| fast.preview(&d, r));
            let next = ms(&|| fast.preview(&d, r));
            println!("{mode:?} {depth} {n}: Prozessor {c:.0} ms, Grafikkarte zuerst {first:.0} ms, danach {next:.0} ms ({} Durchgänge)", g.runs() - before);
        }
    }
}

/// Größte Abweichung und Anteil der Punkte, die um mehr als eine Tonstufe abweichen.
fn differ(a: &PixelBuf, b: &PixelBuf) -> (f32, f64) {
    let (mut max, mut bad) = (0f32, 0u64);
    for y in 0..a.h as i32 {
        for x in 0..a.w as i32 {
            let (p, q) = (a.px(x, y), b.px(x, y));
            let k = p[3].min(q[3]) / 255.0;
            let e = (0..3).fold((p[3] - q[3]).abs(), |e, i| e.max((p[i] - q[i]).abs() * k));
            max = max.max(e);
            bad += u64::from(e > 1.01);
        }
    }
    (max, bad as f64 / (a.w as f64 * a.h as f64))
}

#[test]
fn heavy_filters_match_the_processor() {
    use pixelflop_core::kernel::{Engine, Kernel, Path, on_cpu};
    let Some(g) = gpu() else { return };
    let pts: Vec<[i32; 2]> = (0..180).map(|i| [(i * 7) % 41 - 20, (i * 11) % 37 - 18]).collect();
    let list = [
        ("Bewegung", Kernel::Streak { n: 60, path: Path::Line { d: [40.0, -33.0] } }),
        ("Drehung", Kernel::Streak { n: 60, path: Path::Spin { c: [500.0, 420.0], a: 0.2 } }),
        ("Zoom", Kernel::Streak { n: 60, path: Path::Zoom { c: [600.0, 300.0], a: 0.3 } }),
        ("Pfad", Kernel::Streak { n: 60, path: Path::Bend { len: 50.0, bend: 0.8, a: 0.6 } }),
        ("Blende", Kernel::Points { pts: &pts, boost: 3.0 }),
        ("Form", Kernel::Points { pts: &pts, boost: 0.0 }),
        ("Matter", Kernel::Bilateral { r: 12, th: 30.0 }),
        ("Ölfarbe", Kernel::Quadrants { r: 5 }),
    ];
    for depth in [8, 16, 32] {
        let mut b = picture(1100, 1300, 3, true);
        b.set_depth(depth);
        for (n, k) in &list {
            let t = std::time::Instant::now();
            let a = on_cpu(&b, k);
            let cpu = t.elapsed();
            let t = std::time::Instant::now();
            let o = g.filter(&b, k).unwrap_or_else(|| panic!("{n}: nicht gerechnet"));
            let (max, bad) = differ(&a, &o);
            println!("{depth} Bit {n}: Abweichung {max:.3}, Anteil {bad:.6}, Prozessor {cpu:?}, Grafikkarte {:?}", t.elapsed());
            assert!(bad < 0.001, "{n}: {max} {bad}");
            assert_eq!(a.depth(), o.depth());
        }
    }
    // Kleinigkeiten bleiben auf dem Prozessor.
    assert!(g.filter(&picture(50, 50, 1, false), &list[0].1).is_none());
}

#[test]
fn large_brushes_match_the_processor() {
    use pixelflop_core::kernel::use_engine;
    use pixelflop_core::paint::{Brush, PaintKind, Stroke};
    let Some(g) = gpu() else { return };
    let base = Arc::new(picture(2200, 1800, 3, false));
    let paint = |hard: f32| {
        let mut buf = (*base).clone();
        let mut s = Stroke::new(PaintKind::Brush, Brush { size: 900.0, hardness: hard, roundness: 0.6, angle: 25.0, flow: 0.3, spacing: 0.02, ..Default::default() }, [200, 30, 60, 255], base.clone());
        let t = std::time::Instant::now();
        for p in [[600.0, 700.0], [900.0, 800.0], [1500.0, 1100.0]] {
            s.to(&mut buf, p, 1.0);
        }
        (buf, t.elapsed())
    };
    for hard in [0.0, 0.6, 1.0] {
        use_engine(None);
        let (a, cpu) = paint(hard);
        let before = g.runs();
        use_engine(Some(g.clone()));
        let (b, card) = paint(hard);
        use_engine(None);
        assert!(g.runs() > before, "nicht auf der Grafikkarte gemalt");
        let (max, bad) = differ(&a, &b);
        println!("Pinsel {hard}: Abweichung {max:.3}, Prozessor {cpu:?}, Grafikkarte {card:?}");
        assert!(max <= 1.01 && bad == 0.0);
    }
}

/// Dasselbe Modell auf beiden Wegen gerendert: Helligkeit und Anteile müssen im Mittel übereinstimmen.
#[test]
fn rendering_matches_the_processor() {
    use pixelflop::cad::beam::{Beam, Studio};
    use pixelflop_cad::light::{Form, Lamp, Lens, Pano};
    use pixelflop_cad::make::{Prim, primitive};
    use pixelflop_cad::math::{Bounds, Frame, Map};
    use pixelflop_cad::skin::{Finish, Grain, Skin, Tex};
    use pixelflop_cad::trace::{Env, Film, Part, Shot};
    use pixelflop_cad::view::{Camera, Item};
    static DIR: std::sync::Once = std::sync::Once::new();
    DIR.call_once(|| pixelflop::settings::use_home(std::env::temp_dir().join(format!("pixelflop-gpu-{}", std::process::id()))));
    let h: Harness<'_, App> = Harness::builder().wgpu().build_eframe(|cc| {
        let mut a = App::new(&cc.egui_ctx, Settings::default());
        a.use_gpu(cc.wgpu_render_state.as_ref());
        a
    });
    let Some(beam): Option<Arc<Beam>> = h.state().cad.beam.clone() else { return println!("Keine geeignete Grafikkarte, übersprungen.") };
    let at = |x: f64, y: f64, z: f64| Frame { o: [x, y, z], ..Frame::XY };
    let solid = |p, s, f: Frame, n| Arc::new(primitive(p, s, &f, n).unwrap());
    let list = [
        (solid(Prim::Box, [30.0, 30.0, 20.0], at(500.0, 0.0, 0.0), 1), Some(Grain::Wood), [0.8, 0.6, 0.4], Finish { gloss: 0.5, metal: false, clear: 0.0 }),
        (solid(Prim::Sphere, [22.0, 0.0, 0.0], at(530.0, -12.0, 11.0), 2), None, [0.9, 0.7, 0.3], Finish { gloss: 0.7, metal: true, clear: 0.0 }),
        (solid(Prim::Torus, [30.0, 8.0, 0.0], at(465.0, -12.0, 4.0), 3), Some(Grain::Marble), [0.8, 0.1, 0.1], Finish { gloss: 0.9, metal: false, clear: 0.0 }),
        (solid(Prim::Cylinder, [14.0, 24.0, 0.0], at(500.0, -32.0, 0.0), 4), None, [0.6, 0.8, 0.9], Finish { gloss: 0.95, metal: false, clear: 0.8 }),
        (solid(Prim::Cylinder, [20.0, 6.0, 0.0], at(535.0, -42.0, 0.0), 5), Some(Grain::Turned), [0.7, 0.7, 0.72], Finish { gloss: 0.6, metal: true, clear: 0.0 }),
    ];
    let mut all = Bounds::default();
    let parts: Vec<Part> = list
        .iter()
        .map(|(s, grain, color, finish)| {
            all.join(&s.bounds());
            let mut item = Item::new(s.clone(), *color);
            item.tex = grain.map(|g| (Arc::new(Tex::new(&Skin { grain: g, size: 40.0 }, color.map(|c| (c * 255.0) as u8), &Default::default(), &s.bounds()).unwrap()), Map::shift([3.0, 0.0, 0.0])));
            if grain.is_none() {
                item.tint = vec![(0, [0.2, 0.3, 0.9], 1.0)];
            }
            Part { item, finish: *finish }
        })
        .collect();
    let mut cam = Camera::default();
    cam.fit(&all, 1.25);
    let (w, hh) = (200, 160);
    let base = Shot { w, h: hh, clean: 0.0, ..Default::default() };
    let px = (0..64 * 32).map(|i| if i == 8 * 64 + 40 { [300.0; 3] } else { [0.3, 0.35, 0.4] }).collect();
    let sky = Some(Arc::new(Pano::new(64, 32, px).unwrap()));
    let lamps = Form::ALL.map(|f| Lamp { way: [[-120.0, 45.0], [-20.0, 25.0], [90.0, 55.0]][f as usize], power: 0.8, ..Lamp::new(f) }).to_vec();
    for (name, shot, persp) in [
        ("Studio", base.clone(), true),
        ("Abend durchsichtig", Shot { env: Env::Sunset, transparent: true, turn: 40.0, ..base.clone() }, true),
        ("Himmel, Boden", Shot { env: Env::Sky, back: None, ..base.clone() }, false),
        ("Leuchten", Shot { env: Env::Dark, power: 0.0, lamps, ..base.clone() }, true),
        ("Rundumbild", Shot { sky, power: 0.0, back: None, ..base.clone() }, true),
        ("Unschärfe", Shot { lens: Lens { mm: 30.0, blur: 0.6, focus: Some([500.0, -15.0, 20.0]) }, ..base.clone() }, true),
    ] {
        let cam = Camera { persp, ..cam };
        let mut fast = Studio::new(Some(&beam), &parts, &cam, &shot);
        assert!(fast.fast(), "{name}: nicht auf der Grafikkarte");
        let mut a = Film::new(w, hh, true);
        let start = std::time::Instant::now();
        // In zwei Schritten, wie in der laufenden Vorschau.
        assert!(fast.expose(&mut a, 100, &|_| true) && fast.expose(&mut a, 156, &|_| true) && fast.fast(), "{name}");
        let quick = start.elapsed();
        let mut b = Film::new(w, hh, true);
        let start = std::time::Instant::now();
        assert!(Studio::new(None, &parts, &cam, &shot).expose(&mut b, 256, &|_| true));
        println!("{name}: Grafikkarte {quick:?}, Prozessor {:?}", start.elapsed());
        if let Ok(d) = std::env::var("PIXELFLOP_SHOTS") {
            std::fs::write(format!("{d}/beam-{}-a.rgba", name.len()), fast.job.develop(&a)).unwrap();
            std::fs::write(format!("{d}/beam-{}-b.rgba", name.len()), fast.job.develop(&b)).unwrap();
        }
        // Kacheln von 8 mal 8 Bildpunkten vergleichen, dort hebt sich das Rauschen weitgehend auf.
        let tile = |f: &Film, x: usize, y: usize| -> [f32; 16] {
            let mut s = [0.0; 16];
            for i in 0..64 {
                let (d, m) = (&f.dots[(y + i / 8) * w + x + i % 8], &f.more[(y + i / 8) * w + x + i % 8]);
                let v = [d.c[0], d.c[1], d.c[2], d.a, d.n[0], d.n[1], d.n[2], d.k[0], d.k[1], d.k[2], m.glow[0], m.shine[0], m.body[1], m.shade, m.cover, m.wide];
                (0..16).for_each(|k| s[k] += v[k] / (64.0 * f.rays as f32));
            }
            s
        };
        let (mut sum, mut most) = ([0.0f32; 16], 0.0f32);
        for y in (0..hh).step_by(8) {
            for x in (0..w).step_by(8) {
                let (p, q) = (tile(&a, x, y), tile(&b, x, y));
                for k in 0..16 {
                    sum[k] += p[k] - q[k];
                    most = most.max((p[k] - q[k]).abs() / (0.25 + q[k].abs()));
                }
            }
        }
        let n = (w * hh / 64) as f32;
        println!("  {:?} {most}", sum.map(|v| (v / n * 1e4).round() / 1e4));
        assert!(sum.iter().all(|v| (v / n).abs() < 0.006), "{name}: im Mittel verschieden {:?}", sum.map(|v| v / n));
        assert!(most < 0.3, "{name}: {most}");
    }
}
