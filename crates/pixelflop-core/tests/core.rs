use pixelflop_core::adjust::*;
use pixelflop_core::blend::*;
use pixelflop_core::buffer::*;
use pixelflop_core::compose::Compositor;
use pixelflop_core::document::*;
use pixelflop_core::history::History;
use pixelflop_core::io::{self, flat, project, psd};
use pixelflop_core::paint::*;
use pixelflop_core::selection::{self, Combine};
use pixelflop_core::shape::*;
use pixelflop_core::text::*;
use pixelflop_core::transform::*;
use pixelflop_core::{filters, ops::AlignTo};
use std::sync::Arc;

const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const WHITE: Rgba = [255; 4];

fn doc(w: u32, h: u32, c: Rgba) -> Document {
    Document::new(w, h, 72.0, Some(c), "Hintergrund")
}
fn flat(d: &Document) -> PixelBuf {
    Compositor::default().flatten(d)
}
/// Bild mit vielen verschiedenen Farben und Deckkraftstufen.
fn colorful(w: u32, h: u32) -> PixelBuf {
    let mut p = PixelBuf::new(w, h);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            p.set(x, y, [(x * 7 % 256) as u8, (y * 5 % 256) as u8, ((x + y) * 3 % 256) as u8, if x < 3 { (x * 100) as u8 } else { 255 }]);
        }
    }
    p
}
fn near(a: Rgba, b: Rgba, t: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= t)
}

#[test]
fn opaque_layer_is_reproduced_exactly() {
    let p = colorful(90, 130);
    let d = Document::from_layers(90, 130, 72.0, vec![Layer::raster("a", p.clone(), 0, 0)]);
    let f = flat(&d);
    for y in 0..130 {
        for x in 0..90 {
            if p.get(x, y)[3] > 0 {
                assert!(near(f.get(x, y), p.get(x, y), 1), "{x},{y}");
            }
        }
    }
}

#[test]
fn blend_modes_match_formulas() {
    for (m, want) in [
        (BlendMode::Multiply, [100, 0, 0, 255]),
        (BlendMode::Screen, [255, 100, 100, 255]),
        (BlendMode::Difference, [155, 100, 100, 255]),
        (BlendMode::Darken, [100, 0, 0, 255]),
        (BlendMode::LinearDodge, [255, 100, 100, 255]),
    ] {
        let mut d = doc(4, 4, [100, 100, 100, 255]);
        let mut l = Layer::raster("r", PixelBuf::filled(4, 4, RED), 0, 0);
        l.blend = m;
        d.insert_above_active(l);
        assert!(near(flat(&d).get(1, 1), want, 1), "{m:?} {:?}", flat(&d).get(1, 1));
    }
    // Jeder Modus muss für alle Eingaben im gültigen Bereich bleiben.
    let v = [0.0, 0.2, 0.5, 0.8, 1.0];
    for m in BlendMode::ALL {
        for a in v {
            for b in v {
                for c in blend(*m, [a, b, 0.3], [b, a, 0.9]) {
                    assert!((-0.001..=1.001).contains(&c), "{m:?} {a} {b} -> {c}");
                }
            }
        }
    }
}

#[test]
fn opacity_mask_and_clipping() {
    let mut d = doc(10, 10, WHITE);
    let mut l = Layer::raster("r", PixelBuf::filled(5, 10, RED), 0, 0);
    l.opacity = 0.5;
    d.insert_above_active(l);
    assert!(near(flat(&d).get(2, 2), [255, 128, 128, 255], 1));
    assert_eq!(flat(&d).get(7, 2), WHITE);
    // Schnittmaske färbt nur die Fläche darunter.
    d.active_mut().unwrap().opacity = 1.0;
    let mut c = Layer::raster("b", PixelBuf::filled(10, 10, BLUE), 0, 0);
    c.clip = true;
    d.insert_above_active(c);
    assert_eq!(flat(&d).get(2, 2), BLUE);
    assert_eq!(flat(&d).get(7, 2), WHITE);
    // Maske blendet die obere Hälfte aus.
    d.selection = Some(Arc::new(selection::rect(10, 10, IRect::new(0, 5, 10, 10))));
    assert!(d.mask_from_selection(true));
    assert_eq!(flat(&d).get(2, 2), RED);
    assert_eq!(flat(&d).get(2, 7), BLUE);
}

#[test]
fn groups_pass_through_and_isolate() {
    let mut d = doc(4, 4, [100, 100, 100, 255]);
    let mut m = Layer::raster("m", PixelBuf::filled(4, 4, [128, 128, 128, 255]), 0, 0);
    m.blend = BlendMode::Multiply;
    let id = d.insert_above_active(m);
    let before = flat(&d);
    let g = d.group_selected("G").unwrap();
    assert_eq!(d.layers.len(), 2);
    assert_eq!(flat(&d), before);
    d.layer_mut(g).unwrap().blend = BlendMode::Normal;
    assert_eq!(flat(&d).get(0, 0), [128, 128, 128, 255]);
    assert!(d.layer(id).is_some());
    assert!(d.ungroup(g));
    assert_eq!(d.layers.len(), 2);
    assert_eq!(flat(&d), before);
}

#[test]
fn adjustments_neutral_and_effective() {
    let p = colorful(64, 64);
    for a in Adjustment::catalog() {
        let neutral = !matches!(
            a,
            Adjustment::BlackWhite { .. }
                | Adjustment::PhotoFilter { .. }
                | Adjustment::Invert
                | Adjustment::Posterize { .. }
                | Adjustment::Threshold { .. }
                | Adjustment::GradientMap { .. }
                | Adjustment::Grain { .. }
        );
        let o = apply_to_pixels(&p, &a);
        let same = p.data.iter().zip(&o.data).all(|(a, b)| a.abs_diff(*b) <= 1);
        assert_eq!(same, neutral, "{}", a.name(false));
    }
    let g = PixelBuf::filled(2, 2, [100, 150, 200, 255]);
    let on = |a| apply_to_pixels(&g, &a).get(0, 0);
    assert_eq!(on(Adjustment::Invert), [155, 105, 55, 255]);
    assert_eq!(on(Adjustment::Threshold { level: 128.0 }), WHITE);
    let up = on(Adjustment::BrightnessContrast { brightness: 60.0, contrast: 0.0 });
    assert!(up[0] > 100 && up[2] > 200);
    let bw = on(Adjustment::HueSaturation { ranges: [[0.0, -100.0, 0.0]; 7], colorize: false });
    assert!(bw[0].abs_diff(bw[1]) <= 1 && bw[1].abs_diff(bw[2]) <= 1);
    let l = curve_lut(&[[0.0, 0.0], [64.0, 40.0], [192.0, 220.0], [255.0, 255.0]]);
    assert!((l[64] * 255.0 - 40.0).abs() < 0.1 && l.windows(2).all(|w| w[1] >= w[0]));
}

#[test]
fn adjustment_layer_equals_direct_adjustment() {
    let mut p = colorful(50, 50);
    p.data.chunks_exact_mut(4).for_each(|c| c[3] = 255);
    let a = Adjustment::Vibrance { vibrance: 40.0, saturation: 20.0 };
    let mut d = Document::from_layers(50, 50, 72.0, vec![Layer::raster("a", p.clone(), 0, 0)]);
    d.insert_above_active(Layer::new("v", LayerKind::Adjustment(a.clone())));
    let (x, y) = (flat(&d), apply_to_pixels(&p, &a));
    assert!(x.data.iter().zip(&y.data).all(|(a, b)| a.abs_diff(*b) <= 1));
}

#[test]
fn cube_lut() {
    let mut s = String::from("TITLE \"x\"\nLUT_3D_SIZE 2\n");
    for b in 0..2 {
        for g in 0..2 {
            for r in 0..2 {
                s += &format!("{r} {g} {b}\n");
            }
        }
    }
    let l = Lut3D::parse_cube("x", &s).unwrap();
    let p = colorful(20, 20);
    let o = apply_to_pixels(&p, &Adjustment::ColorLookup(Some(Arc::new(l))));
    assert!(p.data.iter().zip(&o.data).all(|(a, b)| a.abs_diff(*b) <= 1));
    assert!(Lut3D::parse_cube("x", "LUT_3D_SIZE 2\n0 0 0").is_err());
}

#[test]
fn every_filter_runs_at_defaults_and_limits() {
    let p = colorful(40, 30);
    let mut unchanged = vec![];
    for f in filters::FILTERS {
        let d = filters::defaults(f);
        let o = filters::apply(f.id, &p, &d, [0, 0, 0, 255], WHITE);
        assert_eq!((o.w, o.h), (p.w, p.h), "{}", f.id);
        if o == p {
            unchanged.push(f.id);
        }
        for pick in [0, 1] {
            let v: Vec<f32> = f.params.iter().map(|p| if pick == 0 { p.min } else { p.max }).collect();
            filters::apply(f.id, &p, &v, [0, 0, 0, 255], WHITE);
        }
        filters::apply(f.id, &PixelBuf::filled(1, 1, RED), &d, RED, BLUE);
        filters::apply(f.id, &PixelBuf::new(5, 3), &d, RED, BLUE);
    }
    // Das Testbild liegt schon im sendefähigen Farbbereich, und „Foto entwickeln“ beginnt neutral.
    unchanged.retain(|i| !["ntsc", "develop"].contains(i));
    assert!(unchanged.is_empty(), "ohne Wirkung: {unchanged:?}");
}

#[test]
fn blur_keeps_flat_areas_and_energy() {
    let c = PixelBuf::filled(50, 50, [90, 120, 200, 255]);
    for s in [0.5, 3.0, 20.0] {
        assert!(filters::gaussian(&c, s).data.chunks_exact(4).all(|p| near([p[0], p[1], p[2], p[3]], [90, 120, 200, 255], 1)));
    }
    let mut m = Mask::new(101, 101, 0);
    for y in 40..61 {
        for x in 40..61 {
            m.set(x, y, 255);
        }
    }
    let b = m.blur(6.0);
    let sum = |m: &Mask| m.data.iter().map(|v| *v as f64).sum::<f64>();
    assert!((sum(&b) / sum(&m) - 1.0).abs() < 0.02);
}

#[test]
fn selections() {
    let r = selection::rect(100, 100, IRect::new(20, 20, 60, 60));
    let g = selection::grow(&r, 5.0);
    assert_eq!(g.bounds(), IRect::new(15, 15, 65, 65));
    assert_eq!(g.get(16, 16), 0, "Ecken werden rund");
    assert_eq!(selection::shrink(&r, 5.0).bounds(), IRect::new(25, 25, 55, 55));
    let s = selection::combine(Some(&r), selection::rect(100, 100, IRect::new(0, 0, 40, 100)), Combine::Subtract).unwrap();
    assert_eq!(s.bounds(), IRect::new(40, 20, 60, 60));
    assert!(selection::combine(Some(&r), selection::rect(100, 100, IRect::new(0, 0, 5, 5)), Combine::Intersect).is_none());
    let len: i32 = selection::outline(&r).iter().map(|[a, b]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs()).sum();
    assert_eq!(len, 160);
    let e = selection::ellipse(100, 100, 10.0, 10.0, 90.0, 90.0);
    let area = e.data.iter().map(|v| *v as f32 / 255.0).sum::<f32>();
    assert!((area - 5026.5).abs() < 40.0, "{area}");
}

#[test]
fn distance_transform_is_exact() {
    let (w, h) = (37, 23);
    let pts = [(3, 4), (30, 20), (18, 1)];
    let d = selection::distance_to(w, h, |i| pts.contains(&(i % w, i / w)));
    for y in 0..h {
        for x in 0..w {
            let e = pts.iter().map(|(a, b)| (x as f32 - *a as f32).hypot(y as f32 - *b as f32)).fold(f32::MAX, f32::min);
            assert!((d[y * w + x] - e).abs() < 0.01);
        }
    }
}

#[test]
fn magic_wand_respects_borders() {
    let mut p = PixelBuf::filled(30, 30, WHITE);
    for y in 0..30 {
        p.set(15, y, [0, 0, 0, 255]);
    }
    let m = selection::wand(&p, 2, 2, 10, true, false);
    assert_eq!(m.bounds(), IRect::new(0, 0, 15, 30));
    assert_eq!(selection::wand(&p, 2, 2, 10, false, false).bounds(), IRect::new(0, 0, 30, 30));
}

#[test]
fn brush_opacity_is_capped_per_stroke() {
    let mut buf = PixelBuf::filled(80, 40, WHITE);
    let b = Brush { size: 20.0, opacity: 0.5, hardness: 1.0, ..Default::default() };
    let mut s = Stroke::new(PaintKind::Brush, b, [0, 0, 0, 255], Arc::new(buf.clone()));
    for x in [20.0, 60.0, 20.0, 60.0] {
        s.to(&mut buf, [x, 20.0], 1.0);
    }
    assert!(near(buf.get(40, 20), [128, 128, 128, 255], 2), "{:?}", buf.get(40, 20));
    assert_eq!(buf.get(40, 5), WHITE);
}

#[test]
fn eraser_lock_and_selection() {
    let mut buf = PixelBuf::filled(40, 40, RED);
    let b = Brush { size: 30.0, hardness: 1.0, ..Default::default() };
    let mut s = Stroke::new(PaintKind::Eraser, b.clone(), RED, Arc::new(buf.clone()));
    s.selection = Some(selection::rect(40, 40, IRect::new(0, 0, 20, 40)));
    s.to(&mut buf, [20.0, 20.0], 1.0);
    assert_eq!(buf.get(15, 20)[3], 0);
    assert_eq!(buf.get(25, 20), RED);
    let mut e = PixelBuf::new(40, 40);
    let mut s = Stroke::new(PaintKind::Brush, b, RED, Arc::new(e.clone()));
    s.lock_alpha = true;
    s.to(&mut e, [20.0, 20.0], 1.0);
    assert!(e.content_bounds().is_empty());
}

#[test]
fn spot_healing_removes_a_blemish() {
    let mut p = PixelBuf::new(120, 120);
    for y in 0..120 {
        for x in 0..120 {
            p.set(x, y, [100 + (x / 2) as u8, 120, 140, 255]);
        }
    }
    let clean = p.clone();
    for y in 55..65 {
        for x in 55..65 {
            p.set(x, y, [10, 10, 10, 255]);
        }
    }
    let mut s = Stroke::new(PaintKind::SpotHeal, Brush { size: 22.0, hardness: 1.0, ..Default::default() }, RED, Arc::new(p.clone()));
    s.to(&mut p, [60.0, 60.0], 1.0);
    s.finish(&mut p);
    for y in 50..70 {
        for x in 50..70 {
            assert!(near(p.get(x, y), clean.get(x, y), 6), "{x},{y} {:?} {:?}", p.get(x, y), clean.get(x, y));
        }
    }
}

#[test]
fn all_paint_kinds_run() {
    let base = Arc::new(colorful(60, 60));
    let src = base.clone();
    for k in [
        PaintKind::Pencil,
        PaintKind::Clone { source: src.clone(), dx: 10, dy: 5 },
        PaintKind::Heal { source: src.clone(), dx: 10, dy: 5 },
        PaintKind::Dodge(Tone::Midtones),
        PaintKind::Burn(Tone::Shadows),
        PaintKind::Sponge { saturate: true },
        PaintKind::Blur,
        PaintKind::Sharpen,
        PaintKind::Smudge,
        PaintKind::ColorReplace,
    ] {
        let mut buf = (*base).clone();
        let mut s = Stroke::new(k.clone(), Brush { size: 15.0, ..Default::default() }, RED, base.clone());
        s.to(&mut buf, [20.0, 20.0], 1.0);
        s.to(&mut buf, [40.0, 30.0], 1.0);
        s.to(&mut buf, [-20.0, 90.0], 1.0);
        s.finish(&mut buf);
        assert_ne!(buf, *base, "{k:?}");
    }
    for (n, _, b) in presets() {
        let mut buf = PixelBuf::filled(200, 100, WHITE);
        let mut s = Stroke::new(PaintKind::Brush, b, RED, Arc::new(buf.clone()));
        (2..18).for_each(|x| {
            s.to(&mut buf, [x as f32 * 10.0, 50.0], 1.0);
        });
        assert!(buf.data.iter().any(|v| *v < 250), "{n}");
    }
}

#[test]
fn transforms_are_lossless_where_possible() {
    let p = colorful(31, 17);
    let mut d = Document::from_layers(31, 17, 72.0, vec![Layer::raster("a", p.clone(), 0, 0)]);
    d.guides_v = vec![5.0];
    d.rotate_quarter(1);
    assert_eq!((d.width, d.height, d.guides_h[0]), (17, 31, 5.0));
    d.rotate_quarter(3);
    assert_eq!(*d.layers[0].pixels, p);
    d.flip(true);
    d.flip(true);
    d.flip(false);
    d.flip(false);
    assert_eq!(*d.layers[0].pixels, p);
    assert_eq!(d.guides_v, vec![5.0]);
}

#[test]
fn resample_keeps_flat_color_and_shift_is_exact() {
    let c = PixelBuf::filled(33, 21, [10, 200, 90, 255]);
    for m in [Resample::Nearest, Resample::Bilinear, Resample::Bicubic, Resample::Lanczos] {
        for (w, h) in [(7, 5), (100, 80)] {
            assert!(resample(&c, w, h, m).data.chunks_exact(4).all(|p| near([p[0], p[1], p[2], p[3]], [10, 200, 90, 255], 1)));
        }
    }
    let p = colorful(20, 20);
    let (o, x, y) = warp_quad(&p, &rect_quad(IRect::from_size(7, -3, 20, 20)));
    assert_eq!((o, x, y), (p, 7, -3));
}

#[test]
fn homography_maps_corners() {
    let q = [[10.0, 5.0], [90.0, 15.0], [80.0, 70.0], [5.0, 60.0]];
    let h = rect_to_quad(40.0, 30.0, &q);
    for (p, want) in [[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [0.0, 30.0]].iter().zip(q) {
        let m = map(&h, *p);
        assert!((m[0] - want[0]).abs() < 0.01 && (m[1] - want[1]).abs() < 0.01);
        let b = map(&invert(&h).unwrap(), m);
        assert!((b[0] - p[0]).abs() < 0.01 && (b[1] - p[1]).abs() < 0.01);
    }
}

#[test]
fn crop_moves_groups_once() {
    let mut d = doc(50, 50, WHITE);
    d.insert_above_active(Layer::raster("r", PixelBuf::filled(5, 5, RED), 20, 20));
    d.group_selected("G");
    d.set_canvas(IRect::new(10, 10, 40, 40), false);
    assert_eq!((d.width, d.height), (30, 30));
    assert_eq!(flat(&d).get(10, 10), RED);
    assert_eq!(flat(&d).get(9, 9), WHITE);
}

#[test]
fn text_and_shapes_render_and_stay_editable() {
    let t = TextSpec { text: "Äpfel\nzwei".into(), size: 40.0, matrix: [1.0, 0.0, 0.0, 1.0, 20.0, 50.0], ..Default::default() };
    let mut l = Layer::text("t", t);
    let a = l.content_bounds();
    assert!(a.w() > 40 && a.h() > 50, "{a:?}");
    transform_layer(&mut l, &affine([2.0, 0.0, 0.0, 2.0, 0.0, 0.0]));
    assert!(matches!(l.kind, LayerKind::Text(_)));
    assert!((l.content_bounds().w() - a.w() * 2).abs() < 6);
    for warp in 1..=3 {
        let t = TextSpec { text: "Bogen".into(), warp, ..Default::default() };
        assert!(Layer::text("t", t).content_bounds().w() > 20);
    }
    let boxed = TextSpec { text: "eins zwei drei vier fünf sechs sieben".into(), size: 20.0, box_width: Some(100.0), align: Align::Justify, ..Default::default() };
    let b = Layer::text("t", boxed).content_bounds();
    assert!(b.w() <= 104 && b.h() > 50, "{b:?}");
    for kind in [
        ShapeKind::Rect { radius: 0.0 },
        ShapeKind::Rect { radius: 8.0 },
        ShapeKind::Ellipse,
        ShapeKind::Triangle,
        ShapeKind::Polygon { sides: 5, inner: 0.5 },
        ShapeKind::Line,
        ShapeKind::Arrow,
        ShapeKind::Heart,
        ShapeKind::Bubble,
    ] {
        let s = ShapeSpec {
            kind: kind.clone(),
            w: 60.0,
            h: 40.0,
            matrix: [1.0, 0.0, 0.0, 1.0, 10.0, 10.0],
            fill: Some(FillSpec::Solid(RED)),
            stroke: Some(BLUE),
            stroke_width: 4.0,
            stroke_pos: StrokePos::Inside,
            dash: 0.0,
        };
        let b = Layer::shape("s", s).content_bounds();
        assert!((b.w() - 60).abs() <= 10 && b.x0 >= 5, "{kind:?} {b:?}");
    }
}

#[test]
fn layer_styles_render_outside_and_inside() {
    let mut d = doc(100, 100, WHITE);
    let mut l = Layer::raster("r", PixelBuf::filled(40, 40, RED), 30, 30);
    l.style_mut().stroke = StrokeFx { on: true, color: [0, 0, 255], opacity: 1.0, size: 4.0, pos: StrokePos::Outside, blend: BlendMode::Normal };
    d.insert_above_active(l);
    let f = flat(&d);
    assert_eq!(f.get(28, 50), BLUE);
    assert_eq!(f.get(24, 50), WHITE);
    assert_eq!(f.get(50, 50), RED);
    let s = d.active_mut().unwrap().style_mut();
    s.stroke.on = false;
    s.drop_shadow.on = true;
    s.drop_shadow.opacity = 1.0;
    let f = flat(&d);
    // Licht von links oben: Schatten rechts unten.
    assert!(f.get(74, 74)[0] < 200 && f.get(26, 26)[0] > 230, "{:?} {:?}", f.get(74, 74), f.get(26, 26));
    let s = d.active_mut().unwrap().style_mut();
    for o in [&mut s.inner_shadow.on, &mut s.outer_glow.on, &mut s.inner_glow.on, &mut s.bevel.on, &mut s.satin.on, &mut s.gradient.on, &mut s.pattern.on] {
        *o = true;
    }
    assert_ne!(flat(&d), f);
}

#[test]
fn smart_objects_keep_the_original() {
    let mut d = doc(60, 60, WHITE);
    let p = colorful(30, 30);
    d.insert_above_active(Layer::raster("r", p, 10, 10));
    let before = flat(&d);
    let c = Compositor::default();
    assert!(d.to_smart(&c));
    assert!(flat(&d).data.iter().zip(&before.data).all(|(a, b)| a.abs_diff(*b) <= 1));
    let l = d.active_mut().unwrap();
    transform_layer(l, &affine([0.1, 0.0, 0.0, 0.1, 0.0, 0.0]));
    transform_layer(l, &affine([10.0, 0.0, 0.0, 10.0, 0.0, 0.0]));
    assert!(flat(&d).data.iter().zip(&before.data).all(|(a, b)| a.abs_diff(*b) <= 3), "nach Verkleinern und Vergrößern unverändert");
    assert!(d.filter_active("gaussian", &[3.0], RED, WHITE));
    assert_ne!(flat(&d), before);
}

#[test]
fn layer_operations() {
    let c = Compositor::default();
    let mut d = doc(40, 40, WHITE);
    let id = d.insert_above_active(Layer::raster("r", PixelBuf::filled(10, 10, RED), 5, 5));
    d.align(AlignTo::Right);
    assert_eq!(d.layer(id).unwrap().x, 30);
    d.align(AlignTo::CenterV);
    assert_eq!(d.layer(id).unwrap().y, 15);
    d.selection = Some(Arc::new(selection::rect(40, 40, IRect::new(30, 15, 35, 25))));
    assert!(d.layer_via(true, "neu"));
    assert_eq!(d.layers.len(), 3);
    assert_eq!(d.active_layer().unwrap().content_bounds(), IRect::new(30, 15, 35, 25));
    let f = flat(&d);
    assert_eq!(f.get(36, 20), RED);
    assert!(d.merge(&c));
    assert_eq!(d.layers.len(), 2);
    assert_eq!(flat(&d), f);
    let top = d.active;
    assert!(d.reorder(top, false));
    assert_eq!(flat(&d).get(36, 20), WHITE);
    assert!(d.reorder(top, true));
    d.merge_visible(&c, "alles");
    assert_eq!((d.layers.len(), flat(&d)), (1, f.clone()));
    d.flatten(&c, "Hintergrund");
    assert_eq!(flat(&d), f);
    d.remove_layer(d.active);
    assert!(d.layers.is_empty());
    flat(&d);
}

#[test]
fn drag_layers_into_groups() {
    let mut d = doc(10, 10, WHITE);
    let a = d.insert_above_active(Layer::raster("a", PixelBuf::new(1, 1), 0, 0));
    let g = d.insert_above_active(Layer::group("g", vec![]));
    assert!(d.move_layer_to(a, g, false, true));
    assert_eq!(d.path_of(a), Some(vec![1, 0]));
    assert!(!d.move_layer_to(g, a, true, false), "Gruppe nicht in sich selbst");
    let bg = d.layers[0].id;
    assert!(d.move_layer_to(a, bg, false, false));
    assert_eq!(d.path_of(a), Some(vec![0]));
}

fn rich_doc() -> Document {
    let mut d = doc(64, 48, WHITE);
    d.dpi = 300.0;
    d.insert_above_active(Layer::raster("Übung ★", colorful(30, 20), 5, -4));
    d.active_mut().unwrap().blend = BlendMode::Multiply;
    d.active_mut().unwrap().opacity = 0.6;
    d.selection = Some(Arc::new(selection::ellipse(64, 48, 5.0, 2.0, 30.0, 14.0)));
    d.mask_from_selection(true);
    d.group_selected("Gruppe");
    let mut c = Layer::raster("clip", PixelBuf::filled(64, 48, BLUE), 0, 0);
    c.visible = false;
    d.insert_above_active(c);
    d
}

#[test]
fn project_round_trip() {
    let mut d = rich_doc();
    d.insert_above_active(Layer::new("k", LayerKind::Adjustment(Adjustment::Exposure { exposure: 0.4, offset: 0.0, gamma: 1.1 })));
    d.insert_above_active(Layer::text("T", TextSpec { text: "Hallo".into(), matrix: [1.0, 0.0, 0.0, 1.0, 4.0, 40.0], ..Default::default() }));
    d.active_mut().unwrap().style_mut().drop_shadow.on = true;
    d.insert_above_active(Layer::raster("s", colorful(20, 20), 30, 20));
    d.to_smart(&Compositor::default());
    d.selection = Some(Arc::new(selection::rect(64, 48, IRect::new(1, 2, 9, 9))));
    d.channels.push(Channel { name: "A1".into(), spot: None, data: Arc::new(Mask::new(64, 48, 77)) });
    let v = project::encode(&d).unwrap();
    let e = project::decode(&v).unwrap();
    assert_eq!(flat(&d), flat(&e));
    assert_eq!((e.dpi, &e.selection, &e.channels), (300.0, &d.selection, &d.channels));
    assert_eq!(e.active_layer().unwrap().name, "s");
    let names = |d: &Document| d.all_layers().iter().map(|l| l.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&d), names(&e));
    // Beschädigte Dateien ergeben Fehler, keinen Absturz.
    for n in (0..v.len()).step_by(v.len() / 60 + 1) {
        assert!(project::decode(&v[..n]).is_err());
    }
    let mut newer = v.clone();
    newer[9] = 99;
    assert!(matches!(project::decode(&newer), Err(io::Error::NewerVersion)));
}

#[test]
fn reads_projects_from_the_html_version() {
    let p = colorful(8, 6);
    let png = flat::encode(&p, &Default::default(), &Default::default()).unwrap();
    let json = format!(
        r##"{{"width":20,"height":10,"dpi":72,"activeIndex":0,"nameSeq":2,"layers":[{{"name":"Alt","visible":true,"opacity":0.5,"blendMode":"multiply","tint":"#ff8000","x":3,"y":2,"locked":false,"bytes":{}}}]}}"##,
        png.len()
    );
    let mut v = b"PIXELFLOP\x01".to_vec();
    v.extend((json.len() as u32).to_le_bytes());
    v.extend(json.as_bytes());
    v.extend(&png);
    let d = project::decode(&v).unwrap();
    let l = &d.layers[0];
    assert_eq!((l.name.as_str(), l.x, l.y, l.blend), ("Alt", 3, 2, BlendMode::Multiply));
    assert_eq!(l.style.as_ref().unwrap().color.fill, FillSpec::Solid([255, 128, 0, 255]));
    assert_eq!(l.pixels.get(5, 3), p.get(5, 3));
}

#[test]
fn psd_round_trip() {
    let d = rich_doc();
    let c = Compositor::default();
    let (v, notes) = psd::encode(&d, &c, false).unwrap();
    assert!(notes.is_empty());
    let e = psd::decode(&v, "x").unwrap().doc;
    assert_eq!(e.dpi, 300.0);
    let names = |d: &Document| d.all_layers().iter().map(|l| (l.name.clone(), l.visible, l.blend, l.is_group())).collect::<Vec<_>>();
    assert_eq!(names(&d), names(&e));
    assert!(flat(&d).data.iter().zip(&flat(&e).data).all(|(a, b)| a.abs_diff(*b) <= 2));
    for n in (0..v.len()).step_by(v.len() / 200 + 1) {
        let _ = psd::decode(&v[..n], "x");
        let mut b = v.clone();
        b[n] ^= 0xff;
        let _ = psd::decode(&b, "x");
    }
}

#[test]
fn flat_formats_round_trip() {
    let mut p = colorful(40, 30);
    p.data.chunks_exact_mut(4).for_each(|c| c[3] = 255);
    for f in flat::Format::ALL {
        let v = flat::encode(&p, &Default::default(), &flat::ExportOptions { format: f, quality: 95, dpi: 300.0, ..Default::default() }).unwrap();
        let o = io::open_bytes(&v, f.ext(), "x").unwrap().doc;
        assert_eq!((o.width, o.height), (40, 30), "{}", f.name());
        if matches!(f, flat::Format::Png | flat::Format::Jpeg) {
            assert_eq!(o.dpi, 300.0);
        }
        if f.only_float() {
            let q = &o.layers[0].pixels;
            assert_eq!(o.depth, 32);
            assert!((0..30).all(|y| (0..40).all(|x| close(q.px(x, y), p.px(x, y), if f == flat::Format::Hdr { 16.0 } else { 0.1 }))), "{}", f.name());
        } else if !matches!(f, flat::Format::Jpeg | flat::Format::Gif) {
            assert_eq!(*o.layers[0].pixels, p, "{}", f.name());
        }
    }
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#f00"/></svg>"##;
    let d = io::open_bytes(svg, "svg", "x").unwrap().doc;
    assert_eq!((d.width, flat(&d).get(500, 500)), (1024, RED));
    assert!(io::open_bytes(b"kein Bild", "png", "x").is_err());
}

#[test]
fn history_undo_redo_shares_pixels() {
    let mut d = doc(100, 100, WHITE);
    let mut h = History::new("Neu", d.clone());
    d.insert_above_active(Layer::raster("r", PixelBuf::filled(10, 10, RED), 0, 0));
    h.push("Ebene", &d);
    // Der aktuelle Schritt zählt nicht, der ältere hält nur noch die gemeinsame Ebene.
    assert!(h.bytes() <= 40_000, "{}", h.bytes());
    assert_eq!(h.goto(0).layers.len(), 1);
    assert!(h.can_redo());
    assert_eq!(h.goto(1), d);
}

// ------------------------------------------------------------ 16 Bit, Farbprofile, CMYK

use pixelflop_core::color::{self, Intent, Mode, Proof};

fn ramp16(w: u32) -> PixelBuf {
    let v: Vec<u16> = (0..w * 4).flat_map(|i| { let v = 30_000 + (i % w) as u16; [v, v / 2, 65535 - v, 65535] }).collect();
    PixelBuf::from_u16(w, 4, &v).unwrap()
}
fn close(a: [f32; 4], b: [f32; 4], t: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= t)
}
fn doc_of(p: PixelBuf) -> Document {
    let mut d = Document::from_layers(p.w, p.h, 300.0, vec![Layer::raster("a", p, 0, 0)]);
    d.active = d.layers[0].id;
    d
}
fn picture() -> PixelBuf {
    let mut p = PixelBuf::new(64, 48);
    for y in 0..48 {
        for x in 0..64 {
            p.set(x, y, [60 + x as u8 * 2, 70 + y as u8 * 2, 190 - x as u8, if x < 8 { 0 } else { 255 }]);
        }
    }
    p
}

#[test]
fn sixteen_bit_survives_compositing_and_files() {
    let src = ramp16(256);
    let mut d = doc_of(src.clone());
    d.set_depth(16);
    let c = Compositor::default();
    assert_eq!(c.flatten(&d).to_u16(), src.to_u16());
    for f in [flat::Format::Png, flat::Format::Tiff] {
        let v = flat::encode(&src, &d.color, &flat::ExportOptions { format: f, ..Default::default() }).unwrap();
        let o = flat::open(&v, "", "x").unwrap();
        assert_eq!(o.doc.depth, 16, "{f:?}");
        assert_eq!(o.doc.layers[0].pixels.to_u16(), src.to_u16(), "{f:?}");
        let v = flat::encode(&src, &d.color, &flat::ExportOptions { format: f, depth: 8, ..Default::default() }).unwrap();
        assert_eq!(flat::open(&v, "", "x").unwrap().doc.depth, 8);
    }
    let (v, _) = psd::encode(&d, &c, false).unwrap();
    let o = psd::decode(&v, "x").unwrap().doc;
    assert_eq!((o.depth, o.layers[0].pixels.to_u16()), (16, src.to_u16()));
    let v = project::encode(&d).unwrap();
    assert_eq!(project::decode(&v).unwrap().layers[0].pixels.to_u16(), src.to_u16());
}

#[test]
fn sixteen_bit_adjustments_do_not_band() {
    let mut d = doc_of(ramp16(256));
    d.set_depth(16);
    // Starke Aufhellung: Bei 8 Bit blieben nur wenige Stufen übrig.
    let mut ch: [LevelsChannel; 4] = Default::default();
    ch[0].in_black = 116.0;
    ch[0].in_white = 119.0;
    assert!(d.adjust_active(&Adjustment::Levels(ch)));
    let v = d.layers[0].pixels.to_u16();
    let steps: std::collections::HashSet<u16> = v.chunks_exact(4).map(|c| c[0]).collect();
    assert!(steps.len() > 200, "{}", steps.len());
}

#[test]
fn profile_conversion_keeps_the_look() {
    let mut d = doc_of(picture());
    d.set_depth(16);
    let c = Compositor::default();
    let before = c.view(&d, d.rect(), &Proof::default());
    for p in color::builtins().into_iter().filter(|p| p.mode == Mode::Rgb) {
        d.convert_profile(p.clone(), Intent::Relative);
        let now = c.view(&d, d.rect(), &Proof::default());
        assert!(close(before.px(30, 20), now.px(30, 20), 2.0), "{} {:?} {:?}", p.name, before.px(30, 20), now.px(30, 20));
    }
    // Zuweisen lässt die Zahlen stehen und ändert das Aussehen.
    let n = d.layers[0].pixels.px(30, 20);
    assert!(d.assign_profile(color::srgb()));
    assert_eq!(n, d.layers[0].pixels.px(30, 20));
    assert!(!d.assign_profile(color::coated()));
}

#[test]
fn cmyk_document_round_trip() {
    let c = Compositor::default();
    let mut d = doc_of(picture());
    let rgb = c.view(&d, d.rect(), &Proof::default());
    d.convert_profile(color::coated(), Intent::Perceptual);
    assert!(d.color.is_cmyk() && d.layers[0].pixels.k.is_some());
    let shown = c.view(&d, d.rect(), &Proof::default());
    assert!(close(rgb.px(30, 20), shown.px(30, 20), 14.0), "{:?} {:?}", rgb.px(30, 20), shown.px(30, 20));
    let flat_px = c.flatten(&d);
    let same = |a: &PixelBuf, b: &PixelBuf, t: f32, what: &str| {
        for (x, y) in [(20, 10), (50, 40), (33, 21)] {
            assert!(close(a.px(x, y), b.px(x, y), t), "{what} {:?} {:?}", a.px(x, y), b.px(x, y));
            assert!((a.black(x, y) - b.black(x, y)).abs() <= t, "{what} K {} {}", a.black(x, y), b.black(x, y));
        }
    };
    for depth in [8, 16] {
        d.set_depth(depth);
        let o = psd::decode(&psd::encode(&d, &c, false).unwrap().0, "x").unwrap().doc;
        assert_eq!((o.color.mode, o.depth), (Mode::Cmyk, depth));
        assert_eq!(o.color.profile().id(), color::coated().id());
        same(&c.flatten(&o), &flat_px, 0.01, "psd");
        let o = project::decode(&project::encode(&d).unwrap()).unwrap();
        same(&c.flatten(&o), &flat_px, 0.01, "projekt");
        for f in [flat::Format::Tiff, flat::Format::Jpeg] {
            let v = flat::encode(&flat_px, &d.color, &flat::ExportOptions { format: f, quality: 100, ..Default::default() }).unwrap();
            let o = flat::open(&v, "", "x").unwrap().doc;
            assert_eq!(o.color.mode, Mode::Cmyk, "{f:?}");
            assert_eq!(o.color.profile().id(), color::coated().id());
            same(&c.flatten(&o), &flat_px, 3.0, f.ext());
        }
    }
    // PNG kennt kein CMYK und wird nach sRGB umgerechnet.
    let v = flat::encode(&flat_px, &d.color, &Default::default()).unwrap();
    let o = flat::open(&v, "", "x").unwrap().doc;
    assert_eq!(o.color.mode, Mode::Rgb);
    assert!(close(c.flatten(&o).px(30, 20), shown.px(30, 20), 2.0));
    d.convert_profile(color::srgb(), Intent::Perceptual);
    assert!(d.layers[0].pixels.k.is_none());
    assert!(close(c.flatten(&d).px(30, 20), shown.px(30, 20), 2.0));
}

#[test]
fn cmyk_ink_rules() {
    let mut d = doc_of(PixelBuf::filled(32, 32, WHITE));
    d.convert_profile(color::coated(), Intent::Perceptual);
    let at = |d: &Document| {
        let p = &d.layers[0].pixels;
        let q = p.px(4, 4);
        [255.0 - q[0], 255.0 - q[1], 255.0 - q[2], 255.0 - p.black(4, 4)].map(|v| (v / 2.55).round())
    };
    assert_eq!(at(&d), [0.0; 4]);
    // Reines Schwarz druckt nur mit Schwarz.
    assert!(d.fill_active([0, 0, 0, 255], 1.0));
    assert_eq!(at(&d), [0.0, 0.0, 0.0, 100.0]);
    // Eigene Druckfarben kommen genau so im Bild an.
    let c = d.color.remember([12.0, 80.0, 34.0, 5.0]);
    assert!(d.fill_active([c[0], c[1], c[2], 255], 1.0));
    assert_eq!(at(&d), [12.0, 80.0, 34.0, 5.0]);
    assert!(d.adjust_active(&Adjustment::Invert));
    assert_eq!(at(&d), [88.0, 20.0, 66.0, 95.0]);
    assert!(d.adjust_active(&Adjustment::Threshold { level: 128.0 }));
    assert_eq!(at(&d)[..3], [0.0; 3]);
}

#[test]
fn every_filter_and_mode_runs_in_deep_cmyk() {
    let mut d = doc_of(picture());
    d.set_depth(16);
    d.convert_profile(color::coated(), Intent::Perceptual);
    let c = Compositor::default();
    for f in filters::FILTERS {
        let mut e = d.clone();
        let v: Vec<f32> = f.params.iter().map(|p| p.default).collect();
        e.filter_active(f.id, &v, [0, 0, 0, 255], WHITE);
        e.settle();
        let p = &e.layers[0].pixels;
        assert!(p.deep() && p.k.as_ref().is_some_and(|k| k.deep() && (k.w, k.h) == (p.w, p.h)), "{}", f.id);
    }
    let mut top = Layer::raster("b", picture(), 5, 5);
    top.opacity = 0.7;
    d.layers.push(top);
    for m in BlendMode::ALL {
        d.layers[1].blend = *m;
        let p = c.flatten(&d);
        assert!(p.deep() && p.k.is_some());
    }
}

/// Zwei Ebenen, Gruppe, Maske und Alphakanal in jedem Farbmodus.
fn layered(mode: Mode, depth: u8) -> Document {
    let mut d = doc_of(picture());
    let mut top = Layer::raster("Oben", PixelBuf::filled(20, 12, [200, 60, 40, 255]), 10, 9);
    top.opacity = 0.6;
    top.mask = Some(LayerMask { x: 10, y: 9, outside: 0, enabled: true, linked: true, data: Arc::new(Mask::new(20, 12, 180)) });
    d.layers.push(Layer::group("Gruppe", vec![top]));
    d.set_depth(16);
    if mode != Mode::Rgb {
        d.convert_profile(color::default_for(mode), Intent::Perceptual);
    }
    d.set_depth(depth);
    d
}

#[test]
fn every_mode_survives_files() {
    let c = Compositor::default();
    for (mode, depths) in [(Mode::Rgb, &[8, 16, 32][..]), (Mode::Gray, &[8, 16, 32]), (Mode::Lab, &[8, 16]), (Mode::Cmyk, &[8, 16])] {
        for depth in depths {
            let mut d = layered(mode, *depth);
            d.channels.push(Channel { name: "Gold ä".into(), spot: Some(Spot { color: [200, 160, 40], solidity: 0.5 }), data: Arc::new(Mask::new(64, 48, 90)) });
            d.channels.push(Channel { name: "Auswahl".into(), spot: None, data: Arc::new(Mask::new(64, 48, 33)) });
            let want = c.view(&d, d.rect(), &Proof::default());
            let what = format!("{mode:?} {depth}");
            let same = |o: &Document, t: f32, what: String| {
                assert_eq!((o.color.mode, o.depth), (mode, *depth), "{what}");
                assert_eq!(o.all_layers().len(), 3, "{what}");
                let mut o = o.clone();
                if o.channels.is_empty() {
                    o.channels = d.channels.clone();
                }
                let got = c.view(&o, o.rect(), &Proof::default());
                for (x, y) in [(2, 2), (20, 12), (50, 40)] {
                    assert!(close(want.px(x, y), got.px(x, y), t), "{what} {:?} {:?}", want.px(x, y), got.px(x, y));
                }
            };
            for big in [false, true] {
                let o = psd::decode(&psd::encode(&d, &c, big).unwrap().0, "x").unwrap().doc;
                assert_eq!(o.channels.iter().map(|c| (c.name.as_str(), c.spot, c.data.data[7])).collect::<Vec<_>>(), d.channels.iter().map(|c| (c.name.as_str(), c.spot, c.data.data[7])).collect::<Vec<_>>());
                same(&o, 1.0, format!("psd {big} {what}"));
            }
            let o = project::decode(&project::encode(&d).unwrap()).unwrap();
            same(&o, 0.0, format!("projekt {what}"));
            let v = flat::encode_layered(&d, &c).unwrap().0;
            same(&flat::open(&v, "", "x").unwrap().doc, 1.0, format!("tiff {what}"));
            for n in (0..v.len()).step_by(v.len() / 60 + 1) {
                let _ = flat::open(&v[..n], "tif", "x");
                let mut b = v.clone();
                b[n] ^= 0xff;
                let _ = flat::open(&b, "tif", "x");
            }
        }
    }
}

#[test]
fn lab_keeps_colors_and_blends_like_rgb() {
    let c = Compositor::default();
    let mut d = doc_of(picture());
    d.layers.push(Layer::raster("b", PixelBuf::filled(64, 48, [120, 200, 90, 255]), 0, 0));
    for blend in [BlendMode::Normal, BlendMode::Multiply, BlendMode::Luminosity] {
        d.layers[1].blend = blend;
        let rgb = c.view(&d, d.rect(), &Proof::default());
        let mut l = d.clone();
        l.set_depth(16);
        l.convert_profile(color::default_for(Mode::Lab), Intent::Perceptual);
        assert!(l.color.is_lab() && l.layers[0].pixels.lab);
        let lab = c.view(&l, l.rect(), &Proof::default());
        // Gemischt wird in einem größeren RGB-Raum, deshalb der Spielraum.
        let t = if blend == BlendMode::Normal { 1.0 } else { 30.0 };
        assert!(close(rgb.px(30, 20), lab.px(30, 20), t), "{blend:?} {:?} {:?}", rgb.px(30, 20), lab.px(30, 20));
    }
    d.convert_profile(color::default_for(Mode::Lab), Intent::Perceptual);
    let white = d.color.tint([255; 4]).px;
    assert!(close(white, [255.0, 128.0, 128.0, 255.0], 0.6), "{white:?}");
    let before = c.flatten(&d);
    d.adjust_active(&Adjustment::Invert);
    d.settle();
    d.adjust_active(&Adjustment::Invert);
    d.settle();
    assert!(close(before.px(30, 20), c.flatten(&d).px(30, 20), 3.0));
}

#[test]
fn gray_and_duotone() {
    let c = Compositor::default();
    let mut d = layered(Mode::Gray, 8);
    assert!(c.flatten(&d).is_grey());
    // Farbige Pinselstriche und Filter bleiben grau.
    d.select_layer(d.layers[0].id);
    d.fill_active([255, 0, 0, 255], 1.0);
    d.settle();
    assert!(d.layers[0].pixels.is_grey());
    for f in [flat::Format::Png, flat::Format::Jpeg, flat::Format::Tiff] {
        let v = flat::encode(&c.flatten(&d), &d.color, &flat::ExportOptions { format: f, ..Default::default() }).unwrap();
        assert_eq!(flat::open(&v, "", "x").unwrap().doc.color.mode, Mode::Gray, "{f:?}");
    }
    d.set_duotone(vec![color::DuoInk::new("Schwarz", [0, 0, 0]), color::DuoInk::new("Gold", [220, 170, 60])]);
    let v = c.view(&d, d.rect(), &Proof::default()).px(50, 40);
    assert!(v[0] > v[2] + 5.0, "{v:?}");
    let o = project::decode(&project::encode(&d).unwrap()).unwrap();
    assert_eq!(o.color.duo, d.color.duo);
    d.convert_profile(color::srgb(), Intent::Perceptual);
    assert!(close(c.flatten(&d).px(50, 40), v, 3.0), "{:?} {v:?}", c.flatten(&d).px(50, 40));
}

#[test]
fn multichannel_splits_and_joins() {
    let c = Compositor::default();
    let mut d = layered(Mode::Cmyk, 8);
    let want = c.view(&d, d.rect(), &Proof::default());
    d.to_multichannel(&c, ["Cyan", "Magenta", "Gelb", "Schwarz", "Hintergrund"]);
    assert_eq!((d.color.mode, d.channels.len(), d.layers.len()), (Mode::Multichannel, 4, 1));
    let got = c.view(&d, d.rect(), &Proof::default());
    assert!(close(want.px(50, 40), got.px(50, 40), 40.0), "{:?} {:?}", want.px(50, 40), got.px(50, 40));
    let o = psd::decode(&psd::encode(&d, &c, false).unwrap().0, "x").unwrap().doc;
    assert_eq!((o.color.mode, o.channels.len()), (Mode::Multichannel, 4));
    assert!(close(c.view(&o, o.rect(), &Proof::default()).px(50, 40), got.px(50, 40), 1.0));
    d.from_multichannel(&c, color::srgb(), "Bild");
    assert_eq!((d.color.mode, d.channels.len()), (Mode::Rgb, 0));
    assert!(close(c.flatten(&d).px(50, 40), got.px(50, 40), 1.0));
}

#[test]
fn hdr_values_above_white() {
    let c = Compositor::default();
    let f: Vec<f32> = (0..64 * 4).flat_map(|i| { let v = (i % 64) as f32 * 20.0; [v, v * 0.5, 100.0, 255.0] }).collect();
    let mut d = doc_of(PixelBuf::from_f32(64, 4, &f).unwrap());
    d.depth = 32;
    d.settle();
    assert_eq!(c.flatten(&d).px(60, 2)[0], 1200.0);
    d.adjust_active(&Adjustment::Exposure { exposure: -4.0, offset: 0.0, gamma: 1.0 });
    let v = d.layers[0].pixels.px(60, 2);
    assert!(v[0] < 400.0 && v[0] > 200.0, "{v:?}");
    d.adjust_active(&Adjustment::Exposure { exposure: 4.0, offset: 0.0, gamma: 1.0 });
    assert!((d.layers[0].pixels.px(60, 2)[0] - 1200.0).abs() < 2.0);
    for f in [flat::Format::Exr, flat::Format::Hdr, flat::Format::Tiff] {
        let v = flat::encode(&c.flatten(&d), &d.color, &flat::ExportOptions { format: f, ..Default::default() }).unwrap();
        let o = flat::open(&v, "", "x").unwrap().doc;
        assert_eq!(o.depth, 32);
        assert!((o.layers[0].pixels.px(60, 2)[0] - 1200.0).abs() < 8.0, "{f:?} {:?}", o.layers[0].pixels.px(60, 2));
    }
    let mut soft = d.clone();
    soft.tone_down(16, Tonemap::Compress { stops: 0.0 });
    let q = &soft.layers[0].pixels;
    assert!(q.depth() == 16 && q.px(40, 1)[0] < q.px(60, 1)[0] && q.px(63, 1)[0] <= 255.0, "{:?} {:?}", q.px(40, 1), q.px(60, 1));
    d.set_depth(8);
    assert_eq!(d.layers[0].pixels.px(60, 2)[0], 255.0);
}

/// Schreibt Beispieldateien zum Gegenprüfen mit anderen Programmen.
#[test]
#[ignore = "braucht PIXELFLOP_SAMPLES"]
fn write_samples() {
    let dir = std::path::PathBuf::from(std::env::var("PIXELFLOP_SAMPLES").unwrap());
    let c = Compositor::default();
    let mut d = doc_of(picture());
    for (name, p) in [("rgb", color::srgb()), ("cmyk", color::coated())] {
        d.convert_profile(p, Intent::Perceptual);
        for depth in [8, 16] {
            d.set_depth(depth);
            std::fs::write(dir.join(format!("{name}{depth}.psd")), psd::encode(&d, &c, false).unwrap().0).unwrap();
            for f in [flat::Format::Tiff, flat::Format::Jpeg, flat::Format::Png] {
                let v = flat::encode(&c.flatten(&d), &d.color, &flat::ExportOptions { format: f, ..Default::default() }).unwrap();
                std::fs::write(dir.join(format!("{name}{depth}.{}", f.ext())), v).unwrap();
            }
        }
        std::fs::write(dir.join(format!("{name}-soll.png")), flat::encode(&c.view(&d, d.rect(), &Proof::default()), &Default::default(), &Default::default()).unwrap()).unwrap();
    }
    for (name, mode, depth) in [("lab", Mode::Lab, 8), ("lab", Mode::Lab, 16), ("gray", Mode::Gray, 8), ("gray", Mode::Gray, 16), ("gray", Mode::Gray, 32), ("float", Mode::Rgb, 32)] {
        let mut d = doc_of(picture());
        d.set_depth(depth);
        if mode != Mode::Rgb {
            d.convert_profile(color::default_for(mode), Intent::Perceptual);
        }
        std::fs::write(dir.join(format!("{name}{depth}.psd")), psd::encode(&d, &c, false).unwrap().0).unwrap();
        std::fs::write(dir.join(format!("{name}{depth}.psb")), psd::encode(&d, &c, true).unwrap().0).unwrap();
        let v = flat::encode(&c.flatten(&d), &d.color, &flat::ExportOptions { format: flat::Format::Tiff, depth, ..Default::default() }).unwrap();
        std::fs::write(dir.join(format!("{name}{depth}.tif")), v).unwrap();
        std::fs::write(dir.join(format!("{name}{depth}-soll.png")), flat::encode(&c.view(&d, d.rect(), &Proof::default()), &Default::default(), &Default::default()).unwrap()).unwrap();
    }
}

#[test]
fn layer_comps_survive_saving() {
    use pixelflop_core::{buffer::PixelBuf, document::*, io::project, tidy::LayerComp};
    let l = |n: &str| Layer::raster(n, PixelBuf::filled(4, 4, [9, 9, 9, 255]), 0, 0);
    let mut d = Document::from_layers(4, 4, 72.0, vec![l("unten"), l("oben")]);
    let states = d.comp_states();
    d.comps.push(LayerComp { name: "Beide".into(), states });
    d.layers[1].visible = false;
    let mut e = project::decode(&project::encode(&d).unwrap()).unwrap();
    assert!(!e.layers[1].visible);
    assert!(e.apply_comp(0));
    assert!(e.layers[1].visible && e.comps[0].name == "Beide");
}

#[test]
fn smart_objects_keep_their_layers() {
    let c = Compositor::default();
    let mut d = doc(60, 50, WHITE);
    d.insert_above_active(Layer::raster("a", PixelBuf::filled(20, 20, RED), 10, 10));
    let a = d.active;
    d.insert_above_active(Layer::raster("b", PixelBuf::filled(20, 20, BLUE), 20, 15));
    d.selected.push(a);
    let before = flat(&d);
    assert!(d.to_smart(&c), "mehrere Ebenen auf einmal");
    assert_eq!((d.layers.len(), flat(&d)), (2, before.clone()));
    let id = d.active;
    let mut inner = d.smart_content(id).unwrap();
    assert_eq!((inner.layers.len(), inner.width, inner.height), (2, 30, 25));
    assert_eq!(inner.layers[1].rect(), IRect::new(10, 5, 30, 25));
    // Speichern und Laden behält die Ebenen im Inneren.
    let v = project::encode(&d).unwrap();
    assert_eq!(v[9], 5);
    let e = project::decode(&v).unwrap();
    assert_eq!((e.smart_content(e.active).unwrap().layers.len(), flat(&e)), (2, before));
    for n in (0..v.len()).step_by(v.len() / 60 + 1) {
        let mut w = v.clone();
        w[n] ^= 0x55;
        _ = project::decode(&w);
    }
    // Geänderter Inhalt erscheint an derselben Stelle.
    inner.layers.remove(0);
    assert!(d.set_smart_content(id, inner, &c, false));
    assert_eq!((flat(&d).get(12, 12), flat(&d).get(25, 20)), (WHITE, BLUE));
    // Ein Austausch passt sich in den Umriss ein, die Mitte bleibt.
    let new = pixelflop_core::smart::single(&d, "n", Arc::new(PixelBuf::filled(60, 60, RED)));
    assert!(d.set_smart_content(id, new, &c, true));
    assert_eq!(d.layer(id).unwrap().content_bounds(), IRect::new(12, 10, 38, 35));
    let LayerKind::Smart(s) = &d.layer(id).unwrap().kind else { panic!() };
    assert!(s.inner.is_none(), "ein schlichtes Bild liegt nur einmal in der Datei");
}

#[test]
fn stacks_are_computed_across_layers() {
    use pixelflop_core::smart::StackMode;
    let c = Compositor::default();
    let mut d = Document::from_layers(4, 4, 72.0, vec![]);
    for v in [10u8, 20, 90] {
        let l = Layer::raster("s", PixelBuf::filled(4, 4, [v, v, 200, 255]), 0, 0);
        d.layers.push(l);
    }
    d.active = d.layers[2].id;
    d.selected = d.layers.iter().map(|l| l.id).collect();
    assert!(d.to_smart(&c));
    let id = d.active;
    for (m, v) in [(StackMode::Mean, 40), (StackMode::Median, 20), (StackMode::Minimum, 10), (StackMode::Maximum, 90), (StackMode::Sum, 120), (StackMode::Range, 80)] {
        assert!(d.set_stack(id, Some(m), &c));
        assert_eq!(flat(&d).get(1, 1)[0], v, "{m:?}");
    }
    for m in StackMode::ALL {
        d.set_stack(id, Some(m), &c);
        assert_eq!(flat(&d).get(2, 2)[3], 255);
    }
    assert!(d.set_stack(id, None, &c));
    assert_eq!(flat(&d).get(1, 1), [90, 90, 200, 255]);
}

#[test]
fn frames_hold_pictures() {
    use pixelflop_core::shape::SubPath;
    let mut d = doc(80, 60, WHITE);
    let f = d.add_frame("Rahmen", vec![SubPath::rect(IRect::new(10, 10, 50, 30))]).unwrap();
    assert_eq!(d.layer(f).unwrap().content_bounds(), IRect::new(10, 10, 50, 30));
    assert!(d.fill_frame(f, Layer::raster("p", PixelBuf::filled(10, 10, RED), 0, 0)));
    let p = flat(&d);
    assert_eq!((p.get(11, 11), p.get(49, 29), p.get(30, 31), p.get(9, 20)), (RED, RED, WHITE, WHITE));
    assert_eq!(d.frame_of(d.active), Some(f));
    assert!(d.fit_frame(f, false));
    let p = flat(&d);
    assert_eq!((p.get(12, 20), p.get(30, 20)), (WHITE, RED));
    // Alte Fassungen lesen den Rahmen als Gruppe mit Maske.
    assert_eq!(project::encode(&d).unwrap()[9], 4);
    d.insert_above_active(Layer::raster("q", PixelBuf::filled(8, 8, BLUE), 60, 40));
    let before = flat(&d);
    assert!(d.frame_from_active());
    assert_eq!((flat(&d), d.active_layer().unwrap().frame), (before, true));
}

#[test]
fn patterns_from_pictures() {
    use pixelflop_core::tile::Texture;
    let mut p = PixelBuf::filled(4, 4, RED);
    p.set(0, 0, BLUE);
    let mut d = doc(16, 16, WHITE);
    d.insert_above_active(Layer::new("m", LayerKind::Fill(FillSpec::Tile { image: Texture::new("t", &p).unwrap(), scale: 100.0 })));
    let f = flat(&d);
    assert_eq!((f.get(8, 4), f.get(9, 4)), (BLUE, RED));
    let v = project::encode(&d).unwrap();
    assert_eq!((v[9], flat(&project::decode(&v).unwrap())), (5, f));
    d.convert_profile(pixelflop_core::color::coated(), pixelflop_core::color::Intent::Perceptual);
    let o = pixelflop_core::color::to_srgb(flat(&d), &d.color);
    let c = o.get(9, 4);
    assert!(c[0] > 180 && c[1] < 90 && c[2] < 90, "{c:?}");
}

#[test]
fn psd_keeps_adjustments_fills_and_styles() {
    use pixelflop_core::adjust::Adjustment;
    let c = Compositor::default();
    let mut d = Document::new(64, 48, 72.0, Some([230, 240, 250, 255]), "Grund");
    let mut top = Layer::raster("Fleck", colorful(30, 20), 12, 9);
    let mut s = LayerStyle::default();
    (s.stroke.on, s.stroke.size, s.drop_shadow.on, s.pattern.on, s.pattern.opacity) = (true, 3.0, true, true, 0.5);
    top.style = Some(Box::new(s.clone()));
    let mut look = Layer::new("Farbton", LayerKind::Adjustment(Adjustment::HueSaturation { ranges: [[60.0, 20.0, 0.0], [0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3]], colorize: false }));
    let mut m = Mask::new(64, 48, 0);
    m.data[..64 * 24].fill(255);
    look.mask = Some(LayerMask::new(m));
    let mut fill = Layer::new("Verlauf", LayerKind::Fill(s.gradient.fill.clone()));
    (fill.opacity, fill.blend) = (0.5, BlendMode::Multiply);
    let mut g = Layer::group("Gruppe", vec![top]);
    s.drop_shadow.on = false;
    s.pattern.on = false;
    g.style = Some(Box::new(s));
    d.layers.extend([g, fill, look]);
    let want = c.flatten(&d);
    for depth in [8, 16] {
        d.set_depth(depth);
        for ext in ["psd", "psb", "tif"] {
            let v = match ext {
                "tif" => flat::encode_layered(&d, &c).unwrap().0,
                _ => psd::encode(&d, &c, ext == "psb").unwrap().0,
            };
            if let Some(p) = std::env::var_os("PIXELFLOP_FILES") {
                std::fs::write(std::path::Path::new(&p).join(format!("stile{depth}.{ext}")), &v).unwrap();
            }
            let o = io::open_bytes(&v, ext, "x").unwrap();
            assert!(o.notes.is_empty(), "{ext} {depth}: {:?}", o.notes);
            let l = &o.doc.layers;
            assert!(matches!(&l[3].kind, LayerKind::Adjustment(_)) && matches!(&l[2].kind, LayerKind::Fill(FillSpec::Gradient { .. })) && l[1].style.is_some());
            let got = c.flatten(&o.doc);
            let off = want.data.iter().zip(&got.data).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(off <= Some(3), "{ext} {depth}: {off:?}");
        }
    }
}

#[test]
fn the_view_follows_the_monitor() {
    use pixelflop_core::color::{Proof, builtins, to_screen};
    let wide = builtins().into_iter().find(|p| p.name.contains("P3")).unwrap();
    let mut d = Document::new(4, 4, 72.0, Some([255, 0, 0, 255]), "x");
    let see = |d: &Document, screen: Option<&std::sync::Arc<pixelflop_core::color::Profile>>| to_screen(d.layers[0].pixels.as_ref().clone(), &d.color, &Proof { screen: screen.cloned(), ..Default::default() }).get(0, 0);
    assert_eq!(see(&d, None), [255, 0, 0, 255]);
    // Rot aus sRGB ist auf dem größeren Farbraum nicht das kräftigste Rot.
    let p = see(&d, Some(&wide));
    assert!(p[0].abs_diff(234) <= 2 && p[1].abs_diff(51) <= 3 && p[2].abs_diff(35) <= 4, "{p:?}");
    // Ein Bild im Farbraum des Monitors kommt unverändert an.
    d.assign_profile(wide.clone());
    assert_eq!(see(&d, Some(&wide)), [255, 0, 0, 255]);
}

#[test]
fn brushes_follow_pen_and_stroke() {
    use pixelflop_core::paint::{Brush, PaintKind, Pen, Stroke};
    let base = Arc::new(PixelBuf::filled(200, 200, WHITE));
    let draw = |b: Brush, pen: Pen, seed: f32| {
        let mut buf = (*base).clone();
        let mut s = Stroke::new(PaintKind::Brush, b, RED, base.clone());
        s.pen = pen;
        s.to(&mut buf, [60.0 + seed, 100.0], 1.0);
        s.to(&mut buf, [140.0 + seed, 100.0], 1.0);
        s.finish(&mut buf);
        buf
    };
    let spot = |b: Brush, pen: Pen| {
        let mut buf = (*base).clone();
        let mut s = Stroke::new(PaintKind::Brush, b, RED, base.clone());
        s.pen = pen;
        s.to(&mut buf, [100.0, 100.0], 1.0);
        s.finish(&mut buf);
        let hit = |x, y| buf.get(x, y) != WHITE;
        ((0..200).filter(|x| hit(*x, 100)).count(), (0..200).filter(|y| hit(100, *y)).count())
    };
    let b = Brush { size: 60.0, hardness: 1.0, ..Default::default() };
    let (w, h) = spot(b.clone(), Pen { tilt: [0.9, 0.0], turn: 0.0 });
    assert!(w.abs_diff(h) < 3, "ohne Einstellung bleibt die Spitze rund: {w} {h}");
    let t = Brush { tilt: 1.0, ..b.clone() };
    let (w, h) = spot(t.clone(), Pen { tilt: [0.9, 0.0], turn: 0.0 });
    assert!(w as f32 > h as f32 * 1.3, "{w} {h}");
    let (w, h) = spot(t, Pen { tilt: [0.0, 0.9], turn: 0.0 });
    assert!(h as f32 > w as f32 * 1.3, "{w} {h}");
    // Eine flache Spitze dreht sich mit dem Stift.
    let flat = Brush { barrel: true, roundness: 0.3, ..b.clone() };
    let (w, h) = spot(flat.clone(), Pen::default());
    let (w2, h2) = spot(flat, Pen { tilt: [0.0; 2], turn: std::f32::consts::FRAC_PI_2 });
    assert!(w > h * 2 && h2 > w2 * 2, "{w} {h} {w2} {h2}");
    // Je Strich gibt es nur eine Farbe, je Tupfer viele.
    let colours = |per: bool| {
        let o = draw(Brush { size: 12.0, spacing: 1.5, color_jitter: 1.0, per_stroke: per, ..b.clone() }, Pen::default(), 0.0);
        (50..150).map(|x| o.get(x, 100)).filter(|c| *c != WHITE).collect::<std::collections::HashSet<_>>().len()
    };
    let (one, many) = (colours(true), colours(false));
    assert!(one < many && one <= 3, "{one} {many}");
}
