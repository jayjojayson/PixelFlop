//! Text auf Pfaden und in Formen, Absätze, Formate, Suchen und Ersetzen.

use pixelflop_core::shape::{Anchor, ShapeKind, ShapeSpec, SubPath};
use pixelflop_core::text::*;

fn spec(t: &str) -> TextSpec {
    TextSpec { text: t.into(), size: 30.0, color: [20, 40, 90, 255], ..Default::default() }
}
fn bounds(s: &TextSpec) -> [f32; 4] {
    outlines(s).iter().map(|p| p.1.bounds()).fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |a, b| [a[0].min(b.left()), a[1].min(b.top()), a[2].max(b.right()), a[3].max(b.bottom())])
}
fn circle(d: f32) -> Vec<SubPath> {
    ShapeSpec { kind: ShapeKind::Ellipse, w: d, h: d, matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], fill: None, stroke: None, stroke_width: 0.0, stroke_pos: pixelflop_core::document::StrokePos::Center, dash: 0.0 }.doc_subs()
}
fn show(name: &str, s: &TextSpec) {
    if let Ok(d) = std::env::var("PIXELFLOP_SAMPLES") {
        let doc = pixelflop_core::document::Document::from_layers(400, 400, 72.0, vec![pixelflop_core::document::Layer::raster("", pixelflop_core::buffer::PixelBuf::filled(400, 400, [255; 4]), 0, 0), pixelflop_core::document::Layer::text("", TextSpec { matrix: [1.0, 0.0, 0.0, 1.0, 50.0, 50.0], ..s.clone() })]);
        let b = pixelflop_core::io::flat::encode(&pixelflop_core::compose::Compositor::default().flatten(&doc), &Default::default(), &Default::default()).unwrap();
        std::fs::write(format!("{d}/{name}.png"), b).unwrap();
    }
}
const LONG: &str = "Dieser Text füllt eine runde Form von oben bis unten und bricht seine Zeilen so um, dass sie überall genau hineinpassen. Oben und unten sind sie kurz, in der Mitte lang.";

#[test]
fn follows_a_path() {
    let line = |a: [f32; 2], b: [f32; 2]| vec![SubPath { anchors: vec![Anchor::corner(a), Anchor::corner(b)], closed: false, op: None }];
    let flat = bounds(&spec("Pfad"));
    let mut s = spec("Pfad");
    // Eine Gerade nach unten dreht den Text um 90 Grad.
    s.flow = Some(Flow::On { path: line([0.0, 0.0], [0.0, 300.0]), at: 0.0, flip: false });
    let b = bounds(&s);
    assert!((b[3] - flat[2]).abs() < 1.0 && (b[2] + flat[1]).abs() < 1.0, "{flat:?} {b:?}");
    s.flow = Some(Flow::On { path: line([0.0, 0.0], [300.0, 0.0]), at: 0.5, flip: false });
    assert!((bounds(&s)[0] - flat[0] - 150.0).abs() < 1.0, "{:?}", bounds(&s));
    // Über das Ende hinaus verschwindet Text, im Kreis läuft er weiter.
    s.flow = Some(Flow::On { path: line([0.0, 0.0], [40.0, 0.0]), at: 0.0, flip: false });
    assert!(bounds(&s)[2] < flat[2] - 10.0);
    let mut s = spec("Einmal ganz im Kreis herum");
    s.underline = true;
    s.flow = Some(Flow::On { path: circle(140.0), at: 0.9, flip: false });
    let b = bounds(&s);
    assert!(b[0] < -10.0 && b[2] > 150.0 && b[1] < -10.0 && b[3] > 140.0, "{b:?}");
    show("text-kreis", &s);
}

#[test]
fn fills_a_shape() {
    let mut s = spec(LONG);
    s.size = 18.0;
    s.align = Align::Center;
    s.flow = Some(Flow::In { path: circle(300.0), inset: 6.0 });
    assert!(!s.overflows());
    let p = outlines(&s);
    for q in p.iter().flat_map(|p| p.1.points()) {
        assert!((q.x - 150.0).hypot(q.y - 150.0) < 150.0, "{q:?}");
    }
    show("text-form", &s);
    let mut big = s.clone();
    big.size = 60.0;
    assert!(big.overflows());
    let was = bounds(&s);
    assert!(s.to_point() && s.flow.is_none() && s.text.lines().count() > 6);
    let b = bounds(&TextSpec { matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], ..s.clone() });
    assert!((b[2] - b[0] - was[2] + was[0]).abs() < 1.0, "{was:?} {b:?}");
}

#[test]
fn point_and_paragraph_text_keep_their_lines() {
    let mut s = TextSpec { box_width: Some(200.0), ..spec("eins zwei drei vier fünf sechs sieben acht") };
    let was = bounds(&s);
    assert!(s.to_point());
    assert!(s.text.contains('\n') && !s.text.contains(" \n"), "{:?}", s.text);
    let now = bounds(&s);
    assert!(was.iter().zip(now).all(|(a, b)| (a - b).abs() < 0.6), "{was:?} {now:?}");
    assert!(s.to_box() && !s.to_box());
    assert!(was.iter().zip(bounds(&s)).all(|(a, b)| (a - b).abs() < 0.6));
}

#[test]
fn paragraphs_have_their_own_format() {
    let mut s = TextSpec { box_width: Some(300.0), ..spec("eins\nzwei\ndrei") };
    let old = s.par();
    let mut new = old.clone();
    new.align = Align::Right;
    new.indent.before = 40.0;
    let tall = bounds(&s)[3];
    s.restyle_pars(Some((5, 6)), &old, &new);
    assert_eq!((s.pars.len(), s.par_at(1).align, s.par_at(2).align), (1, Align::Right, Align::Left));
    assert!((bounds(&s)[3] - tall - 40.0).abs() < 0.5);
    // Ein neuer Absatz davor verschiebt das Format mit, Teilen verdoppelt es.
    s.retype("null\neins\nzwei\ndrei".into());
    assert_eq!(s.pars.iter().map(|p| p.0).collect::<Vec<_>>(), [2]);
    s.retype("null\neins\nzw\nei\ndrei".into());
    assert_eq!(s.pars.iter().map(|p| p.0).collect::<Vec<_>>(), [2, 3]);
    s.retype("null".into());
    assert!(s.pars.is_empty());
    let mut s = TextSpec { box_width: Some(300.0), ..spec("Einzug") };
    let x = bounds(&s)[0];
    (s.indent.left, s.indent.first) = (20.0, 15.0);
    assert!((bounds(&s)[0] - x - 35.0).abs() < 0.5);
}

#[test]
fn fine_settings_change_the_glyphs() {
    let s = spec("AVAVA x");
    let b = bounds(&s);
    let with = |f: &dyn Fn(&mut Fine)| {
        let mut s = s.clone();
        f(&mut s.fine);
        bounds(&s)
    };
    assert!((with(&|f| f.shift = 50.0)[3] - b[3] + 15.0).abs() < 0.5);
    assert!((with(&|f| f.tall = 2.0)[1] / b[1] - 2.0).abs() < 0.05);
    assert!((with(&|f| f.wide = 2.0)[2] / b[2] - 2.0).abs() < 0.05);
    assert!(with(&|f| f.script = 1)[2] < b[2] * 0.7);
    assert!(with(&|f| f.kerning = false)[2] >= b[2]);
    let f = default_family();
    assert!(chars_of(&f, false, false).contains(&'ß') || cfg!(target_os = "linux"));
    if let Some(f) = readable_families().iter().find(|f| tags_of(f, false, false).iter().any(|t| t == "smcp")) {
        let mut s = TextSpec { family: f.clone(), ..spec("kapitälchen") };
        let was = bounds(&s);
        s.fine.tags = vec!["smcp".into()];
        assert_ne!(bounds(&s), was, "{f}");
    }
}

#[test]
fn finds_replaces_and_follows_styles() {
    let mut s = spec("Haus, Haustür und haus");
    s.restyle(Some((6, 13)), &s.look(), &Look { bold: true, ..s.look() });
    assert_eq!((s.find("haus", false, false).len(), s.find("haus", false, true).len(), s.find("haus", true, false).len()), (3, 2, 1));
    assert_eq!(s.replace("Haus", "Gebäude", true, false), 2);
    assert_eq!(s.text, "Gebäude, Gebäudetür und haus");
    assert!(s.look_at(10).bold && !s.look_at(2).bold && !s.look_at(20).bold);

    let mut red = s.look();
    red.color = [200, 0, 0, 255];
    red.fine.style = Some("Rot".into());
    s.set_range(Some((0, 7)), &red);
    let old = StyleOf::Look(red.clone());
    let new = TextStyle { name: "Signal".into(), of: StyleOf::Look(Look { size: 44.0, ..red.clone() }) };
    assert!(s.follow("Rot", &old, Some(&new)));
    let l = s.look_at(3);
    assert_eq!((l.size, l.fine.style.as_deref(), s.look_at(20).size), (44.0, Some("Signal"), 30.0));
    assert!(s.follow("Signal", &new.of, None) && s.look_at(3).fine.style.is_none() && s.look_at(3).size == 44.0);

    s.family = "Gibt es nicht".into();
    assert_eq!(s.missing(), ["Gibt es nicht"]);
    s.swap_family("Gibt es nicht", &default_family());
    assert!(s.missing().is_empty());
    // Alte Dateien kennen die neuen Felder nicht.
    let v = serde_json::to_value(spec("alt")).unwrap();
    assert!(["fine", "indent", "pars", "flow"].iter().all(|k| v.get(k).is_none()));
    assert_eq!(serde_json::from_value::<TextSpec>(v).unwrap(), spec("alt"));
}

#[test]
fn layers_become_css_and_svg() {
    use pixelflop_core::document::{Document, FillSpec, Layer};
    use pixelflop_core::{figures, io, web};
    let mut s = spec("Hallo");
    s.matrix = [1.0, 0.0, 0.0, 1.0, 20.0, 60.0];
    (s.bold, s.tracking) = (true, 50.0);
    let mut l = Layer::text("Größe & Titel", s);
    l.style = Some(Default::default());
    if let Some(s) = &mut l.style {
        s.drop_shadow.on = true;
        (s.drop_shadow.angle, s.drop_shadow.distance) = (90.0, 10.0);
    }
    let c = web::css(&l);
    for part in [".gro-e-titel {", "font-size: 30px", "font-weight: bold", "letter-spacing: 0.05em", "text-shadow: 0px 10px 12px", "color: #14285a"] {
        assert!(c.contains(part), "{part}: {c}");
    }
    let star = figures::all().iter().find(|f| f.en == "Gear").unwrap();
    let shape = ShapeSpec { kind: ShapeKind::Path(star.path.clone()), w: 100.0, h: 100.0, matrix: [2.0, 0.0, 0.0, 2.0, 10.0, 10.0], fill: Some(FillSpec::Solid([200, 30, 30, 255])), stroke: None, stroke_width: 0.0, stroke_pos: pixelflop_core::document::StrokePos::Center, dash: 0.0 };
    let shape = Layer::shape("Rad", shape);
    let mut doc = Document::new(300, 300, 72.0, Some([255; 4]), "H");
    for (l, path) in [(l, false), (shape, true)] {
        let v = web::svg(&doc, &l).unwrap();
        assert_eq!((v.contains("<path"), v.contains("<image")), (path, !path));
        let back = io::open_bytes(v.as_bytes(), "svg", "x").unwrap().doc;
        let r = l.content_bounds();
        assert!(back.width as i32 >= r.w() - 1, "{} {r:?}", back.width);
        doc.insert_above_active(l);
    }
}

#[test]
fn every_figure_is_a_clean_area() {
    use pixelflop_core::figures;
    for f in figures::all() {
        let (p, w, h) = figures::normal(&f.path).unwrap_or_else(|| panic!("{}", f.de));
        assert!(w > 30.0 && h > 30.0 && w < 112.0 && h < 112.0, "{} {w} {h}", f.de);
        let (m, ..) = pixelflop_core::shape::rasterize_path(&pixelflop_core::shape::combined(&p).unwrap()).unwrap();
        let part = m.data.iter().map(|a| *a as f32 / 255.0).sum::<f32>() / (w * h);
        assert!((0.15..=1.05).contains(&part), "{} {part}", f.de);
    }
    if let Ok(d) = std::env::var("PIXELFLOP_SAMPLES") {
        let one = |(i, f): (usize, &figures::Figure)| {
            let s = ShapeSpec { kind: ShapeKind::Path(f.path.clone()), w: 100.0, h: 100.0, matrix: [1.0, 0.0, 0.0, 1.0, 20.0 + (i % 9) as f32 * 130.0, 20.0 + (i / 9) as f32 * 130.0], fill: Some(pixelflop_core::document::FillSpec::Solid([40, 90, 200, 255])), stroke: None, stroke_width: 0.0, stroke_pos: pixelflop_core::document::StrokePos::Center, dash: 0.0 };
            pixelflop_core::document::Layer::shape(f.de, s)
        };
        let mut doc = pixelflop_core::document::Document::new(1190, 560, 72.0, Some([255; 4]), "H");
        doc.layers.extend(figures::all().iter().enumerate().map(one));
        std::fs::write(format!("{d}/figuren.png"), pixelflop_core::io::flat::encode(&pixelflop_core::compose::Compositor::default().flatten(&doc), &Default::default(), &Default::default()).unwrap()).unwrap();
    }
}
