//! Werkzeuge, Ebenen und Vektoren aus 0.2.1.

use pixelflop_core::buffer::*;
use pixelflop_core::compose::Compositor;
use pixelflop_core::document::*;
use pixelflop_core::io;
use pixelflop_core::paint::*;
use pixelflop_core::segment;
use pixelflop_core::selection;
use pixelflop_core::shape::*;
use pixelflop_core::tile::{self, Tile};
use pixelflop_core::transform;
use pixelflop_core::warp::{Bend, Warp};
use std::sync::Arc;

fn paint(kind: PaintKind, b: Brush, color: Rgba, base: &PixelBuf, pts: &[[f32; 2]]) -> PixelBuf {
    let mut buf = base.clone();
    let mut s = Stroke::new(kind, b, color, Arc::new(base.clone()));
    s.back = [0, 0, 255, 255].into();
    for p in pts {
        s.to(&mut buf, *p, 1.0);
    }
    s.finish(&mut buf);
    buf
}
fn white(w: u32, h: u32) -> PixelBuf {
    PixelBuf::filled(w, h, [255; 4])
}
fn save(name: &str, b: &PixelBuf) {
    if let Some(d) = std::env::var_os("PIXELFLOP_SAMPLES") {
        let o = io::flat::ExportOptions::default();
        std::fs::write(std::path::Path::new(&d).join(name), io::flat::encode(b, &Default::default(), &o).unwrap()).unwrap();
    }
}

#[test]
fn text_formats_follow_their_letters() {
    use pixelflop_core::text::TextSpec;
    let mut s = TextSpec { text: "Hallo Welt".into(), size: 60.0, color: [0, 0, 0, 255], ..Default::default() };
    let old = s.look();
    let mut red = old.clone();
    (red.color, red.size) = ([255, 0, 0, 255], 90.0);
    s.restyle(Some((6, 10)), &old, &red);
    assert_eq!((s.spans.len(), s.spans[0].from, s.spans[0].to), (1, 6, 10));
    // Davor, mittendrin und dahinter tippen, dann löschen.
    s.retype("Na, Hallo Welt".into());
    assert_eq!((s.spans[0].from, s.spans[0].to), (10, 14));
    s.retype("Na, Hallo Weelt!".into());
    assert_eq!((s.spans[0].from, s.spans[0].to), (10, 16));
    s.retype("Hallo Weelt!".into());
    s.retype("Hallo Welt".into());
    assert_eq!((s.spans[0].from, s.spans[0].to), (6, 10));
    s.retype("Hallo".into());
    assert!(s.spans.is_empty());
    s.retype("Hallo Welt".into());
    s.restyle(Some((6, 10)), &old, &red);
    let (img, _, _) = pixelflop_core::text::render(&s);
    let count = |want: [u8; 4]| img.data.chunks_exact(4).filter(|c| **c == want).count();
    assert!(count([255, 0, 0, 255]) > 500 && count([0, 0, 0, 255]) > 500);
    // Eine Änderung am ganzen Text lässt die übrigen Unterschiede stehen.
    let (old, mut new) = (s.look(), s.look());
    new.bold = true;
    s.restyle(None, &old, &new);
    assert!(s.bold && s.spans[0].look.bold && s.spans[0].look.size == 90.0);
}

#[test]
fn text_runs_right_to_left() {
    use pixelflop_core::text::{Dir, TextSpec, outlines};
    // Einzelne Zeichen einfärben und messen, wo sie stehen.
    let left = |t: &str, dir, at: &[usize]| {
        let mut s = TextSpec { text: t.into(), size: 50.0, color: [0, 0, 0, 255], dir, ..Default::default() };
        let old = s.look();
        for (i, k) in at.iter().enumerate() {
            let mut l = old.clone();
            l.color = [i as u8 + 1, 0, 0, 255];
            s.restyle(Some((*k, k + 1)), &old, &l);
        }
        let v = outlines(&s);
        (0..at.len()).map(|i| v.iter().find(|p| p.0[0] == i as u8 + 1).expect("Umriss").1.bounds().left()).collect::<Vec<_>>()
    };
    // Hebräisch: der erste Buchstabe steht rechts.
    let v = left("שלום", Dir::Auto, &[0, 3]);
    assert!(v[0] > v[1], "{v:?}");
    // Zahlen darin bleiben von links nach rechts.
    let v = left("שלום 12", Dir::Auto, &[0, 5, 6]);
    assert!(v[1] < v[2] && v[2] < v[0], "{v:?}");
    // Die Richtung entscheidet, auf welcher Seite der Satz beginnt.
    let (a, b) = (left("ab שלום", Dir::Ltr, &[0, 3]), left("ab שלום", Dir::Rtl, &[0, 3]));
    assert!(a[0] < a[1] && b[0] > b[1], "{a:?} {b:?}");
    if std::env::var_os("PIXELFLOP_SAMPLES").is_some() {
        let mut s = TextSpec { text: "Hallo مرحبا بالعالم 2026\nשלום עולם, guten Tag\nZweite Zeile, Blocksatz mit mehr Text".into(), size: 44.0, box_width: Some(520.0), color: [20, 30, 60, 255], ..Default::default() };
        let old = s.look();
        let mut l = old.clone();
        (l.color, l.size, l.italic, l.underline) = ([220, 40, 60, 255], 70.0, true, true);
        s.restyle(Some((6, 11)), &old, &l);
        s.restyle(Some((55, 60)), &old, &l);
        s.matrix = [1.0, 0.0, 0.0, 1.0, 30.0, 90.0];
        let (img, x, y) = pixelflop_core::text::render(&s);
        let mut b = white(600, 480);
        for (i, j) in (0..img.h as i32).flat_map(|j| (0..img.w as i32).map(move |i| (i, j))) {
            let (c, a) = (img.get(i, j), img.get(i, j)[3] as u32);
            b.set(i + x, j + y, [0, 1, 2, 3].map(|k| if k == 3 { 255 } else { ((c[k] as u32 * a + 255 * (255 - a)) / 255) as u8 }));
        }
        save("text.png", &b);
    }
}

#[test]
fn brush_tips_grain_dual_and_wet_edges() {
    let line = [[30.0, 50.0], [170.0, 50.0]];
    let black = [0, 0, 0, 255];
    let plain = paint(PaintKind::Brush, Brush { size: 40.0, hardness: 0.5, ..Default::default() }, black, &white(200, 100), &line);
    assert_eq!(plain.get(100, 50)[0], 0);
    // Nasse Kanten: innen heller als am Rand.
    let wet = paint(PaintKind::Brush, Brush { size: 40.0, hardness: 0.5, wet: true, ..Default::default() }, black, &white(200, 100), &line);
    let (mid, edge) = (wet.get(100, 50)[0], (30..50).map(|y| wet.get(100, y)[0]).min().unwrap());
    assert!(mid > 100 && edge < mid - 40, "{mid} {edge}");
    // Struktur: Die Fläche ist nicht mehr gleichmäßig.
    let grain = paint(PaintKind::Brush, Brush { size: 40.0, grain: tile::grains(true).into_iter().nth(1), grain_depth: 1.0, ..Default::default() }, black, &white(200, 100), &line);
    let vals: Vec<u8> = (60..140).map(|x| grain.get(x, 50)[0]).collect();
    assert!(vals.iter().max().unwrap() - vals.iter().min().unwrap() > 60);
    // Dualer Pinsel: malt nur innerhalb der Hauptspitze und lässt dort Lücken.
    let dual = paint(PaintKind::Brush, Brush { size: 40.0, dual: Some(Dual { size: 8.0, spacing: 1.0, scatter: 5.0, ..Default::default() }), ..Default::default() }, black, &white(200, 100), &line);
    assert_eq!(dual.get(100, 20), [255; 4]);
    let n = (60..140).filter(|x| dual.get(*x, 50)[0] > 200).count();
    assert!(n > 5 && n < 75, "{n}");
    // Eigene Spitze aus einem Bild: ein Quadrat bleibt ein Quadrat.
    let mut img = PixelBuf::new(30, 30);
    for (x, y) in (0..20).flat_map(|y| (0..20).map(move |x| (x + 5, y + 5))) {
        img.set(x, y, [0, 0, 0, 255]);
    }
    let tip = Tile::tip("Quadrat", &img, None).unwrap();
    assert_eq!((tip.map.w, tip.map.h), (20, 20));
    let sq = paint(PaintKind::Brush, Brush { size: 40.0, tip: Some(tip.clone()), ..Default::default() }, black, &white(100, 100), &[[50.0, 50.0]]);
    assert!(sq.get(33, 33)[0] < 40 && sq.get(66, 66)[0] < 40 && sq.get(28, 28)[0] > 200);
    let b = Brush { tip: Some(tip), ..Default::default() };
    let back: Brush = serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
    assert_eq!(b, back);
    // Alte Pinsel ohne die neuen Angaben bleiben lesbar.
    let old = r#"{"size":24.0,"hardness":0.8,"opacity":1.0,"flow":1.0,"spacing":0.1,"roundness":1.0,"angle":0.0,"size_jitter":0.0,"scatter":0.0,"color_jitter":0.0,"texture":0.0,"smoothing":0.0,"pressure_size":true,"pressure_opacity":false}"#;
    assert_eq!(serde_json::from_str::<Brush>(old).unwrap(), Brush::default());
    // Farbwechsel zur Hintergrundfarbe: Rot und Blau gemischt.
    let jit = paint(PaintKind::Brush, Brush { size: 10.0, spacing: 1.0, back_jitter: 1.0, ..Default::default() }, [255, 0, 0, 255], &white(200, 100), &line);
    let blue: Vec<u8> = (40..160).map(|x| jit.get(x, 50)[2]).collect();
    assert!(blue.iter().max().unwrap() - blue.iter().min().unwrap() > 90);
    let mut sheet = PixelBuf::new(600, 90 * presets().len() as u32);
    for (i, (_, _, b)) in presets().into_iter().enumerate() {
        let wave: Vec<[f32; 2]> = (0..80).map(|i| [30.0 + i as f32 * 6.8, 45.0 + (i as f32 / 10.0).sin() * 18.0]).collect();
        sheet.blit(&paint(PaintKind::Brush, Brush { size: b.size.min(50.0), ..b }, [170, 40, 30, 255], &white(600, 90), &wave), 0, 90 * i as i32);
    }
    save("pinsel.png", &sheet);
    let all = tile::patterns();
    let mut sheet = PixelBuf::new(256 * 4, 256 * 3);
    for (i, p) in all.iter().enumerate() {
        for k in 0..4 {
            sheet.blit(&p.2, (i as i32 % 4) * 256 + k % 2 * 128, (i as i32 / 4) * 256 + k / 2 * 128);
        }
    }
    save("muster.png", &sheet);
}

#[test]
fn pattern_mixer_and_background_eraser() {
    let mut t = PixelBuf::new(2, 1);
    t.set(0, 0, [255, 0, 0, 255]);
    t.set(1, 0, [0, 255, 0, 255]);
    let b = Brush { size: 40.0, hardness: 1.0, ..Default::default() };
    let p = paint(PaintKind::Pattern { tile: Arc::new(t), ox: 0, oy: 0 }, b.clone(), [0; 4], &white(100, 100), &[[50.0, 50.0]]);
    assert_eq!((p.get(50, 50), p.get(51, 50)), ([255, 0, 0, 255], [0, 255, 0, 255]));
    // Mischpinsel: Gelb über Blau gezogen nimmt Blau auf.
    let mut base = white(200, 100);
    for (x, y) in (0..100).flat_map(|y| (0..80).map(move |x| (x, y))) {
        base.set(x, y, [0, 0, 255, 255]);
    }
    let line: Vec<[f32; 2]> = (0..70).map(|i| [20.0 + i as f32 * 2.0, 50.0]).collect();
    let dry = paint(PaintKind::Mixer { wet: 0.0, load: 1.0, mix: 0.5 }, b.clone(), [255, 255, 0, 255], &base, &line);
    let wet = paint(PaintKind::Mixer { wet: 0.8, load: 1.0, mix: 0.7 }, b.clone(), [255, 255, 0, 255], &base, &line);
    let (d, w) = (dry.get(100, 50), wet.get(90, 50));
    assert!(d[0] > 240 && d[2] < 15, "{d:?}");
    assert!(w[2] > 40 && w[2] < 250, "{w:?}");
    // Hintergrund-Radiergummi: Das Blaue verschwindet, das Weiße daneben bleibt.
    let k = PaintKind::BackgroundEraser { tolerance: 0.2, sample: Sampling::Once, contiguous: true, protect: None };
    let e = paint(k, b, [0; 4], &base, &[[70.0, 50.0]]);
    assert_eq!((e.get(70, 50)[3], e.get(84, 50)[3], e.get(20, 50)[3]), (0, 255, 255));
}

#[test]
fn patch_and_content_move() {
    // Verlauf mit einem dunklen Fleck.
    let mut p = PixelBuf::new(200, 100);
    for (x, y) in (0..100).flat_map(|y| (0..200).map(move |x| (x, y))) {
        let v = (80 + x / 2) as u8;
        p.set(x, y, [v, v, 200, 255]);
    }
    let clean = p.clone();
    for (x, y) in (40..60).flat_map(|y| (40..60).map(move |x| (x, y))) {
        p.set(x, y, [255, 0, 0, 255]);
    }
    let doc = |p: &PixelBuf| Document::from_layers(200, 100, 72.0, vec![Layer::raster("a", p.clone(), 0, 0)]);
    let near = |a: Rgba, b: Rgba, t: u8| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= t);
    let mut d = doc(&p);
    d.selection = Some(Arc::new(selection::rect(200, 100, IRect::new(37, 37, 63, 63))));
    assert!(d.patch_active(70, 0, false));
    assert!(near(d.layers[0].pixels.get(50, 50), clean.get(50, 50), 6), "{:?}", d.layers[0].pixels.get(50, 50));
    let mut d = doc(&p);
    d.selection = Some(Arc::new(selection::rect(200, 100, IRect::new(37, 37, 63, 63))));
    assert!(d.content_move(80, 0, false));
    let l = &d.layers[0].pixels;
    assert!(near(l.get(50, 50), clean.get(50, 50), 8), "{:?}", l.get(50, 50));
    assert!(l.get(130, 50)[0] > 200 && l.get(130, 50)[1] < 90, "{:?}", l.get(130, 50));
    let b = d.selection.unwrap().bounds();
    assert_eq!((b.x0, b.x1), (117, 143));
}

#[test]
fn object_is_found_inside_a_frame() {
    // Gemusterter Hintergrund, darauf eine zweifarbige Figur.
    let (w, h) = (640u32, 480u32);
    let mut p = PixelBuf::new(w, h);
    let mut want = Mask::new(w, h, 0);
    for (x, y) in (0..h as i32).flat_map(|y| (0..w as i32).map(move |x| (x, y))) {
        let n = pixelflop_core::filters::rnd(x, y, 3) * 30.0;
        let g = (90.0 + 40.0 * (x as f32 / 60.0).sin() + n) as u8;
        p.set(x, y, [g / 2, g, g / 2 + 20, 255]);
        let body = ((x - 320) as f32 / 90.0).hypot((y - 270) as f32 / 120.0) < 1.0;
        let head = ((x - 320) as f32).hypot((y - 130) as f32) < 50.0;
        if body || head {
            let c = if head { [230, 180, 150] } else { [190, 40, 50] };
            p.set(x, y, [c[0] - n as u8, c[1] - n as u8, c[2] - n as u8, 255]);
            want.set(x, y, 255);
        }
    }
    let t = std::time::Instant::now();
    let m = segment::object(&p, &segment::frame(w, h, IRect::new(200, 60, 440, 420)));
    println!("Objektauswahl: {:?}", t.elapsed());
    let (mut both, mut any) = (0, 0);
    for (a, b) in m.data.iter().zip(&want.data) {
        both += usize::from(*a > 127 && *b > 127);
        any += usize::from(*a > 127 || *b > 127);
    }
    let iou = both as f32 / any as f32;
    assert!(iou > 0.95, "{iou}");
}

fn square(x: f32, y: f32, s: f32, op: Option<BoolOp>) -> SubPath {
    SubPath { anchors: [[x, y], [x + s, y], [x + s, y + s], [x, y + s]].map(Anchor::corner).to_vec(), closed: true, op }
}

#[test]
fn shapes_are_combined() {
    let at = |op: BoolOp, x: i32, y: i32| {
        let s = [square(10.0, 10.0, 40.0, None), square(30.0, 30.0, 40.0, Some(op))];
        let Some((m, mx, my)) = combined(&s).as_ref().and_then(rasterize_path) else { return 0 };
        m.get(x - mx, y - my)
    };
    // Nur erste Fläche, beide, nur zweite.
    let probe = |op| [at(op, 20, 20), at(op, 40, 40), at(op, 60, 60)];
    assert_eq!(probe(BoolOp::Add), [255, 255, 255]);
    assert_eq!(probe(BoolOp::Subtract), [255, 0, 0]);
    assert_eq!(probe(BoolOp::Intersect), [0, 255, 0]);
    assert_eq!(probe(BoolOp::Exclude), [255, 0, 255]);
    // Kreise bleiben auch verrechnet rund.
    let mut a = ShapeSpec { kind: ShapeKind::Ellipse, w: 100.0, h: 100.0, matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], fill: Some(FillSpec::Solid([0, 0, 0, 255])), stroke: None, stroke_width: 0.0, stroke_pos: StrokePos::Center, dash: 0.0 };
    let mut s = a.doc_subs();
    let mut hole = square(45.0, 45.0, 10.0, Some(BoolOp::Subtract));
    hole.closed = true;
    s.push(hole);
    a.kind = ShapeKind::Path(s);
    let (b, x, y) = render(&a);
    let area: f32 = b.data.chunks_exact(4).map(|p| p[3] as f32 / 255.0).sum();
    assert!((area - (std::f32::consts::PI * 2500.0 - 100.0)).abs() < 12.0, "{area}");
    assert_eq!(b.get(50 - x, 50 - y)[3], 0);
}

#[test]
fn vector_masks_links_and_boards() {
    let c = Compositor::default();
    let mut l = Layer::raster("a", PixelBuf::filled(100, 100, [255, 0, 0, 255]), 0, 0);
    l.vector = Some(VectorMask::new(vec![square(20.0, 20.0, 30.0, None)]));
    let mut d = Document::from_layers(100, 100, 72.0, vec![l]);
    let a = |d: &Document, x, y| c.flatten(d).get(x, y)[3];
    assert_eq!((a(&d, 30, 30), a(&d, 60, 60)), (255, 0));
    d.layers[0].translate(20, 20);
    assert_eq!((a(&d, 30, 30), a(&d, 60, 60)), (0, 255));
    // Speichern und Laden, auch mit Verkleinern danach.
    let mut d = io::project::decode(&io::project::encode(&d).unwrap()).unwrap();
    assert_eq!((a(&d, 30, 30), a(&d, 60, 60)), (0, 255));
    d.resize(50, 50, transform::Resample::Bilinear);
    assert_eq!((a(&d, 15, 15), a(&d, 30, 30)), (0, 255));

    // Verknüpfte Ebenen gehen mit.
    let mk = |n: &str| Layer::raster(n, PixelBuf::filled(10, 10, [0, 0, 0, 255]), 0, 0);
    let mut d = Document::from_layers(100, 100, 72.0, vec![mk("1"), mk("2"), mk("3")]);
    let ids: Vec<_> = d.layers.iter().map(|l| l.id).collect();
    d.selected = vec![ids[0], ids[2]];
    d.active = ids[0];
    assert!(d.toggle_link());
    d.select_layer(ids[2]);
    let mut m = d.moving();
    m.sort_unstable();
    assert_eq!(m, vec![ids[0], ids[2]]);
    assert_eq!(io::project::decode(&io::project::encode(&d).unwrap()).unwrap().layers[2].link, d.layers[2].link);

    // Zeichenflächen: Hintergrund, Beschnitt und gewachsene Arbeitsfläche.
    let mut d = Document::from_layers(100, 100, 72.0, vec![mk("1")]);
    assert!(d.add_board("A", d.rect(), Some([255; 4])));
    assert_eq!(d.layers.len(), 1);
    assert!(d.add_board("B", IRect::new(120, 0, 220, 100), Some([0, 255, 0, 255])));
    assert_eq!((d.width, d.height), (220, 100));
    let mut out = mk("Rand");
    out.translate(115, 20);
    d.layers[1].children_mut().unwrap().push(out);
    let f = c.flatten(&d);
    assert_eq!([f.get(5, 5), f.get(50, 50), f.get(110, 50), f.get(118, 25), f.get(122, 25), f.get(200, 50)], [[0, 0, 0, 255], [255; 4], [0; 4], [0; 4], [0, 0, 0, 255], [0, 255, 0, 255]]);
    assert_eq!(c.flatten(&io::project::decode(&io::project::encode(&d).unwrap()).unwrap()), f);
}

#[test]
fn warp_bends_and_perspective_crop_straightens() {
    let mut src = PixelBuf::new(200, 100);
    for (x, y) in (0..100).flat_map(|y| (0..200).map(move |x| (x, y))) {
        let on = (x / 20 + y / 20) % 2 == 0;
        src.set(x, y, if on { [30, 60, 160, 255] } else { [250, 220, 90, 255] });
    }
    let id = transform::affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let (flat, x, y) = Warp::default().render(&src, &id);
    for (px, py) in [(10, 10), (50, 50), (190, 90)] {
        let (a, b) = (flat.get(px - x, py - y), src.get(px, py));
        assert!(a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2), "{a:?} {b:?}");
    }
    let mut sheet = PixelBuf::filled(5 * 320, 2 * 260, [255; 4]);
    for (i, b) in Bend::ALL.into_iter().enumerate() {
        let (p, x, y) = Warp::bend(b, 0.5, 2.0).render(&src, &id);
        assert!(p.w > 0 && p.content_bounds().w() > 80);
        stamp(&mut sheet, &p, (x + 60 + (i as i32 % 5) * 320, y + 80 + (i as i32 / 5) * 260), false, &|_, _| 1.0);
    }
    save("verkruemmen.png", &sheet);

    // Ein schräg fotografiertes Blatt wird wieder rechteckig.
    let quad = [[60.0, 30.0], [240.0, 60.0], [220.0, 210.0], [40.0, 180.0]];
    let (p, x, y) = transform::warp_quad(&src, &quad);
    let mut d = Document::from_layers(300, 240, 72.0, vec![Layer::raster("a", p, x, y)]);
    d.notes.push(Remark { at: quad[2], text: "Ecke".into(), color: [255, 200, 0] });
    assert!(d.crop_quad(&quad, 200, 100));
    let f = Compositor::default().flatten(&d);
    assert_eq!((f.w, f.h), (200, 100));
    for (px, py) in [(10, 10), (30, 10), (110, 50), (190, 90)] {
        let (a, b) = (f.get(px, py), src.get(px, py));
        assert!(a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 12), "{a:?} {b:?}");
    }
    let n = d.notes[0].at;
    assert!((n[0] - 200.0).abs() < 0.1 && (n[1] - 100.0).abs() < 0.1, "{n:?}");
}

/// Dokument mit allem, was die Austauschformate aufnehmen sollen.
fn rich(depth: u8) -> Document {
    let mut grad = white(200, 150);
    for (x, y) in (0..150).flat_map(|y| (0..200).map(move |x| (x, y))) {
        grad.set(x, y, [x as u8, y as u8, 120, 255]);
    }
    let mut a = Layer::raster("Rot & <Blau>", PixelBuf::filled(80, 70, [220, 40, 30, 200]), -10, 20);
    (a.opacity, a.blend) = (0.7, pixelflop_core::blend::BlendMode::Multiply);
    let mut m = Mask::new(200, 150, 0);
    (0..150).for_each(|y| (0..200).for_each(|x| m.set(x, y, (x * 2).min(255) as u8)));
    a.mask = Some(LayerMask::new(m));
    let mut inner = Layer::raster("Innen", PixelBuf::filled(50, 60, [30, 200, 90, 255]), 120, 70);
    inner.blend = pixelflop_core::blend::BlendMode::Screen;
    let mut clip = Layer::raster("Schnitt", PixelBuf::filled(200, 20, [250, 240, 20, 255]), 0, 90);
    clip.clip = true;
    let mut g = Layer::group("Gruppe", vec![inner, clip]);
    (g.opacity, g.blend) = (0.8, pixelflop_core::blend::BlendMode::Normal);
    let mut hidden = Layer::raster("Unsichtbar", PixelBuf::filled(9, 9, [1, 2, 3, 255]), 3, 4);
    hidden.visible = false;
    let mut d = Document::from_layers(200, 150, 150.0, vec![Layer::raster("Grund", grad, 0, 0), a, g, hidden]);
    d.set_depth(depth);
    d
}

#[test]
fn exchange_formats_round_trip() {
    use pixelflop_core::io::{kra, ora, xcf};
    type Enc = fn(&Document) -> io::Result<(Vec<u8>, Vec<io::Note>)>;
    for (name, enc, masks, top) in [("ora", ora::encode as Enc, false, 16u8), ("kra", kra::encode as Enc, true, 32), ("xcf", xcf::encode as Enc, true, 32)] {
        for depth in [8, 16, 32] {
            let d = rich(depth);
            let (data, _) = enc(&d).unwrap();
            if let Some(dir) = std::env::var_os("PIXELFLOP_SAMPLES") {
                std::fs::write(std::path::Path::new(&dir).join(format!("tausch{depth}.{name}")), &data).unwrap();
            }
            let e = io::open_bytes(&data, name, "x").unwrap_or_else(|e| panic!("{name} {depth}: {e}")).doc;
            assert_eq!((e.width, e.height, e.dpi, e.depth), (200, 150, 150.0, depth.min(top)), "{name}");
            let names: Vec<_> = e.layers.iter().map(|l| l.name.as_str()).collect();
            assert_eq!(names, ["Grund", "Rot & <Blau>", "Gruppe", "Unsichtbar"], "{name}");
            assert_eq!(e.layers[2].children().unwrap().len(), 2);
            assert_eq!(e.layers[1].mask.is_some(), masks);
            assert!(!e.layers[3].visible);
            // Das zusammengesetzte Bild muss gleich aussehen.
            let (a, b) = (Compositor::default().flatten(&d), Compositor::default().flatten(&e));
            let far = (0..200 * 150).map(|i| a.at(i * 4).iter().zip(b.at(i * 4)).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)).fold(0.0, f32::max);
            assert!(far <= 2.1, "{name} {depth}: {far}");
        }
    }
    // CMYK bleibt in Krita-Dateien CMYK.
    let mut d = rich(8);
    d.convert_profile(pixelflop_core::color::coated(), pixelflop_core::color::Intent::Relative);
    d.settle();
    let e = io::open_bytes(&kra::encode(&d).unwrap().0, "kra", "x").unwrap().doc;
    assert!(e.color.is_cmyk());
    let (a, b) = (Compositor::default().flatten(&d), Compositor::default().flatten(&e));
    assert!((0..200 * 150).all(|i| (a.k.as_ref().unwrap().at(i * 4)[0] - b.k.as_ref().unwrap().at(i * 4)[0]).abs() <= 2.0));
}

#[test]
fn broken_exchange_files_are_refused() {
    use pixelflop_core::io::{kra, ora, xcf};
    let d = rich(8);
    for data in [ora::encode(&d).unwrap().0, kra::encode(&d).unwrap().0, xcf::encode(&d).unwrap().0] {
        for n in [20, data.len() / 3, data.len() / 2, data.len() - 30] {
            assert!(io::open_bytes(&data[..n], "", "x").is_err());
        }
        // Verfälschte Bytes dürfen nie zum Absturz führen.
        for i in 0..200 {
            let mut v = data.clone();
            let at = (i * 7919 + 13) % v.len().min(6000);
            v[at] ^= 0x5a;
            let _ = io::open_bytes(&v, "", "x");
        }
    }
}

/// Baut eine kleine Paint.NET-Datei nach der Beschreibung des .NET-Formats.
#[test]
fn paint_net_files_are_read() {
    fn s(v: &str) -> Vec<u8> {
        [vec![v.len() as u8], v.as_bytes().to_vec()].concat()
    }
    let i = |v: i32| v.to_le_bytes().to_vec();
    let class = |t: u8, id: i32, name: &str, fields: &[&str], kinds: &[u8], more: &[u8], lib: bool| {
        let mut o = vec![t];
        o.extend(i(id));
        o.extend(s(name));
        o.extend(i(fields.len() as i32));
        fields.iter().for_each(|f| o.extend(s(f)));
        o.extend(kinds);
        o.extend(more);
        if lib {
            o.extend(i(2));
        }
        o
    };
    let mut d = vec![0];
    for v in [1, -1, 1, 0] {
        d.extend(i(v));
    }
    d.push(12);
    d.extend(i(2));
    d.extend(s("PaintDotNet.Data"));
    // Dokument mit Verweis auf die Ebenenliste
    d.extend(class(5, 1, "PaintDotNet.Document", &["layers", "width", "height"], &[2, 0, 0], &[8, 8], true));
    d.push(9);
    d.extend(i(3));
    d.extend(i(4));
    d.extend(i(2));
    d.extend(class(4, 3, "PaintDotNet.LayerList", &["ArrayList+_items", "ArrayList+_size"], &[5, 0], &[8], false));
    d.push(9);
    d.extend(i(4));
    d.extend(i(1));
    d.push(16);
    d.extend(i(4));
    d.extend(i(4));
    d.push(9);
    d.extend(i(5));
    d.extend([13, 3]);
    d.extend(class(5, 5, "PaintDotNet.BitmapLayer", &["properties", "surface", "Layer+properties"], &[2, 2, 2], &[], true));
    for r in [6, 7, 8] {
        d.push(9);
        d.extend(i(r));
    }
    d.extend(class(5, 6, "BitmapLayerProperties", &["blendOp"], &[2], &[], true));
    d.push(9);
    d.extend(i(9));
    d.extend(class(5, 7, "PaintDotNet.Surface", &["scan0", "width", "height", "stride"], &[2, 0, 0, 0], &[8, 8, 8], true));
    d.push(9);
    d.extend(i(10));
    d.extend([i(4), i(2), i(16)].concat());
    d.extend(class(5, 8, "LayerProperties", &["name", "visible", "isBackground", "opacity"], &[1, 0, 0, 0], &[1, 1, 2], true));
    d.push(6);
    d.extend(i(11));
    d.extend(s("Ebene 1"));
    d.extend([1, 1, 128]);
    d.extend(class(5, 9, "PaintDotNet.UserBlendOps+MultiplyBlendOp", &[], &[], &[], true));
    d.extend(class(5, 10, "PaintDotNet.MemoryBlock", &["length64", "hasParent", "deferred"], &[0, 0, 0], &[9, 1, 1], true));
    d.extend(32i64.to_le_bytes());
    d.extend([0, 1, 11]);
    // Unverpackte Pixel in zwei vertauschten Stücken, Blau zuerst.
    d.push(1);
    d.extend(20u32.to_be_bytes());
    let px: Vec<u8> = (0..32).collect();
    for (n, part) in [(1u32, &px[20..]), (0, &px[..20])] {
        d.extend(n.to_be_bytes());
        d.extend((part.len() as u32).to_be_bytes());
        d.extend(part);
    }
    let xml = b"<pdnImage/>";
    let mut f = b"PDN3".to_vec();
    f.extend([xml.len() as u8, 0, 0]);
    f.extend(xml);
    f.extend([0, 1]);
    f.extend(&d);
    let o = io::open_bytes(&f, "pdn", "x").unwrap().doc;
    let l = &o.layers[0];
    assert_eq!((o.width, o.height, l.name.as_str(), l.visible), (4, 2, "Ebene 1", true));
    assert_eq!((l.blend, l.pixels.get(1, 0), l.pixels.get(3, 1)), (pixelflop_core::blend::BlendMode::Multiply, [6, 5, 4, 7], [30, 29, 28, 31]));
    assert!((l.opacity - 128.0 / 255.0).abs() < 1e-6);
    assert!((0..f.len()).all(|n| io::open_bytes(&f[..n], "pdn", "x").is_err()));
}

/// Nur zum Messen: `cargo test --release -p pixelflop-core --test tools photo_timing -- --ignored --nocapture`
#[test]
#[ignore = "misst nur"]
fn photo_timing() {
    use pixelflop_core::{area, carve, filters, photo, segment, stitch};
    let mut p = PixelBuf::new(6000, 4000);
    for y in 0..4000 {
        for x in 0..6000 {
            let v = (filters::rnd(x / 40, y / 40, 3) * 200.0) as u8;
            p.set(x, y, [v, v / 2, 255 - v, 255]);
        }
    }
    let time = |n: &str, f: &dyn Fn()| {
        let t = std::time::Instant::now();
        f();
        println!("{n}: {:?}", t.elapsed());
    };
    let mut deep = p.clone();
    deep.set_depth(32);
    let mut v = vec![0.0; photo::COUNT];
    (v[2], v[3]) = (0.5, 20.0);
    time("develop, nur Licht", &|| _ = photo::develop(&deep, &v));
    (v[8], v[11], v[12], v[13], v[14]) = (30.0, 30.0, 20.0, 25.0, 5.0);
    time("develop, alles", &|| _ = photo::develop(&deep, &v));
    let stroke = |y: f32| area::Stroke { size: 0.05, soft: 0.6, flow: 0.8, erase: false, at: (0..120).map(|i| [i as f32 / 120.0, y + (i as f32 / 9.0).sin() * 0.1]).collect() };
    let area = |f| area::Area { edges: true, v: v[..area::LOCAL].to_vec(), ..area::Area::new(f) };
    let areas = vec![area(area::Form::Line { from: [0.5, 0.1], to: [0.5, 0.6] }), area(area::Form::Brush { strokes: (1..8).map(|i| stroke(i as f32 / 8.0)).collect() })];
    time("develop, alles mit zwei Bereichen", &|| _ = photo::develop_areas(&deep, &v, &areas));
    let mut mid = PixelBuf::filled(2048, 1365, [120, 90, 60, 255]);
    mid.set_depth(32);
    time("develop, 2048 mit zwei Bereichen", &|| _ = photo::develop_areas(&mid, &v, &areas));
    time("carve 90 %", &|| _ = carve::carve(&p, 5400, 4000, None));
    time("Himmel", &|| _ = segment::sky(&p));
    time("Fokus", &|| _ = segment::focus(&p));
    let half = |x| p.crop(pixelflop_core::buffer::IRect::from_size(x, 0, 3600, 4000));
    let two = [half(0), half(2400)];
    time("Panorama", &|| _ = stitch::panorama(&two));
}
