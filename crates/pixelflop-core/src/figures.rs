//! Mitgelieferte Formen, gezeichnet auf einem Feld von 100 × 100.

use crate::shape::{Anchor, BoolOp, SubPath, map_subs};
use std::f32::consts::{PI, TAU};
use std::sync::LazyLock;

pub struct Figure {
    pub de: &'static str,
    pub en: &'static str,
    pub path: Vec<SubPath>,
}

fn poly(p: &[(f32, f32)]) -> SubPath {
    SubPath { anchors: p.iter().map(|p| Anchor::corner([p.0, p.1])).collect(), closed: true, op: None }
}
/// Punkte mit Griffen: Punkt, Griff davor, Griff danach.
fn curve(p: &[[f32; 6]]) -> SubPath {
    SubPath { anchors: p.iter().map(|a| Anchor { p: [a[0], a[1]], hin: [a[2], a[3]], hout: [a[4], a[5]] }).collect(), closed: true, op: None }
}
fn oval(x: f32, y: f32, rx: f32, ry: f32) -> SubPath {
    let (a, b) = (rx * 0.552_285, ry * 0.552_285);
    curve(&[[x, y - ry, x - a, y - ry, x + a, y - ry], [x + rx, y, x + rx, y - b, x + rx, y + b], [x, y + ry, x + a, y + ry, x - a, y + ry], [x - rx, y, x - rx, y + b, x - rx, y - b]])
}
fn round(x: f32, y: f32, r: f32) -> SubPath {
    oval(x, y, r, r)
}
fn slab(x: f32, y: f32, w: f32, h: f32) -> SubPath {
    poly(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)])
}
fn with(mut s: SubPath, op: BoolOp) -> SubPath {
    s.op = Some(op);
    s
}
/// Punkte im Kreis mit wechselndem Abstand zur Mitte.
fn rays(n: usize, r: &[f32]) -> SubPath {
    let m = n * r.len();
    poly(&(0..m).map(|i| (i as f32 / m as f32 * TAU - PI / 2.0, r[i % r.len()])).map(|(a, r)| (50.0 + a.cos() * r, 50.0 + a.sin() * r)).collect::<Vec<_>>())
}
fn turned(mut s: SubPath, deg: f32) -> SubPath {
    let (y, x) = deg.to_radians().sin_cos();
    map_subs(std::slice::from_mut(&mut s), &|p| [50.0 + (p[0] - 50.0) * x - (p[1] - 50.0) * y, 50.0 + (p[0] - 50.0) * y + (p[1] - 50.0) * x]);
    s
}
fn around(n: usize, s: &SubPath) -> Vec<SubPath> {
    (0..n).map(|i| with(turned(s.clone(), i as f32 * 360.0 / n as f32), BoolOp::Add)).collect()
}
fn gear() -> SubPath {
    let n = 10;
    let p: Vec<_> = (0..n)
        .flat_map(|i| [(-0.30, 38.0), (-0.17, 50.0), (0.17, 50.0), (0.30, 38.0)].map(|(d, r)| ((i as f32 + d) / n as f32 * TAU, r)))
        .map(|(a, r)| (50.0 + a.sin() * r, 50.0 - a.cos() * r))
        .collect();
    poly(&p)
}

pub fn all() -> &'static [Figure] {
    static ALL: LazyLock<Vec<Figure>> = LazyLock::new(|| {
        use BoolOp::{Add, Intersect, Subtract};
        let mut v = vec![];
        let mut add = |de, en, path: Vec<SubPath>| v.push(Figure { de, en, path });
        add("Raute", "Diamond", vec![poly(&[(50.0, 0.0), (100.0, 50.0), (50.0, 100.0), (0.0, 50.0)])]);
        add("Parallelogramm", "Parallelogram", vec![poly(&[(25.0, 20.0), (100.0, 20.0), (75.0, 80.0), (0.0, 80.0)])]);
        add("Trapez", "Trapezoid", vec![poly(&[(22.0, 20.0), (78.0, 20.0), (100.0, 80.0), (0.0, 80.0)])]);
        add("Halbkreis", "Half Circle", vec![round(50.0, 75.0, 50.0), with(slab(0.0, 25.0, 100.0, 50.0), Intersect)]);
        add("Viertelkreis", "Quarter Circle", vec![round(0.0, 100.0, 100.0), with(slab(0.0, 0.0, 100.0, 100.0), Intersect)]);
        add("Ring", "Ring", vec![round(50.0, 50.0, 50.0), with(round(50.0, 50.0, 34.0), Subtract)]);
        add("Rahmen", "Frame", vec![slab(0.0, 0.0, 100.0, 100.0), with(slab(14.0, 14.0, 72.0, 72.0), Subtract)]);
        add("Plus", "Plus", vec![slab(34.0, 0.0, 32.0, 100.0), with(slab(0.0, 34.0, 100.0, 32.0), Add)]);
        add("Kreuz", "Cross", vec![poly(&[(16.0, 0.0), (50.0, 34.0), (84.0, 0.0), (100.0, 16.0), (66.0, 50.0), (100.0, 84.0), (84.0, 100.0), (50.0, 66.0), (16.0, 100.0), (0.0, 84.0), (34.0, 50.0), (0.0, 16.0)])]);
        add("Häkchen", "Check Mark", vec![poly(&[(0.0, 54.0), (15.0, 39.0), (37.0, 61.0), (85.0, 13.0), (100.0, 28.0), (37.0, 91.0)])]);
        add("Winkel", "Chevron", vec![poly(&[(20.0, 0.0), (45.0, 0.0), (85.0, 50.0), (45.0, 100.0), (20.0, 100.0), (60.0, 50.0)])]);
        add("Doppelpfeil", "Double Arrow", vec![poly(&[(0.0, 50.0), (28.0, 20.0), (28.0, 39.0), (72.0, 39.0), (72.0, 20.0), (100.0, 50.0), (72.0, 80.0), (72.0, 61.0), (28.0, 61.0), (28.0, 80.0)])]);
        add("Pfeilschild", "Arrow Sign", vec![poly(&[(0.0, 20.0), (72.0, 20.0), (100.0, 50.0), (72.0, 80.0), (0.0, 80.0)])]);
        add("Kreispfeil", "Circular Arrow", vec![
            round(50.0, 54.0, 42.0),
            with(round(50.0, 54.0, 27.0), Subtract),
            with(poly(&[(50.0, 54.0), (50.0, 0.0), (100.0, 0.0), (100.0, 54.0)]), Subtract),
            with(poly(&[(48.0, 0.0), (74.0, 19.5), (48.0, 39.0)]), Add),
        ]);
        add("Blitz", "Lightning", vec![poly(&[(60.0, 0.0), (18.0, 56.0), (46.0, 56.0), (36.0, 100.0), (82.0, 38.0), (53.0, 38.0)])]);
        add("Tropfen", "Drop", vec![curve(&[[50.0, 0.0, 50.0, 0.0, 50.0, 0.0], [84.0, 65.0, 84.0, 45.0, 84.0, 85.0], [50.0, 100.0, 69.0, 100.0, 31.0, 100.0], [16.0, 65.0, 16.0, 85.0, 16.0, 45.0]])]);
        add("Flamme", "Flame", vec![curve(&[
            [54.0, 0.0, 54.0, 0.0, 58.0, 24.0],
            [84.0, 64.0, 84.0, 42.0, 84.0, 86.0],
            [50.0, 100.0, 70.0, 100.0, 30.0, 100.0],
            [16.0, 66.0, 16.0, 86.0, 16.0, 52.0],
            [28.0, 38.0, 24.0, 46.0, 30.0, 48.0],
            [40.0, 50.0, 35.0, 50.0, 42.0, 32.0],
        ])]);
        add("Blatt", "Leaf", vec![curve(&[[100.0, 0.0, 100.0, 0.0, 104.0, 60.0], [30.0, 84.0, 74.0, 98.0, 22.0, 81.0], [18.0, 76.0, 22.0, 81.0, 12.0, 84.0], [4.0, 100.0, 8.0, 92.0, 4.0, 100.0], [0.0, 94.0, 0.0, 94.0, 4.0, 84.0], [14.0, 70.0, 9.0, 77.0, -4.0, 24.0]])]);
        add("Blume", "Flower", [around(6, &oval(50.0, 22.0, 15.0, 22.0)), vec![with(round(50.0, 50.0, 18.0), Add), with(round(50.0, 50.0, 10.0), Subtract)]].concat());
        add("Kleeblatt", "Clover", [around(3, &round(50.0, 28.0, 23.0)), vec![with(poly(&[(46.0, 48.0), (54.0, 48.0), (62.0, 100.0), (38.0, 100.0)]), Add)]].concat());
        add("Mond", "Moon", vec![round(45.0, 50.0, 45.0), with(round(68.0, 40.0, 38.0), Subtract)]);
        add("Sonne", "Sun", [vec![round(50.0, 50.0, 26.0)], around(12, &poly(&[(45.0, 18.0), (50.0, 0.0), (55.0, 18.0)]))].concat());
        add("Wolke", "Cloud", vec![round(26.0, 62.0, 22.0), with(round(50.0, 44.0, 26.0), Add), with(round(76.0, 60.0, 24.0), Add), with(slab(26.0, 56.0, 50.0, 28.0), Add)]);
        add("Strahlenkranz", "Starburst", vec![rays(16, &[50.0, 40.0])]);
        add("Siegel", "Seal", [vec![round(50.0, 50.0, 43.0)], around(18, &round(50.0, 8.0, 8.0))].concat());
        add("Funkeln", "Sparkle", vec![curve(&[[50.0, 0.0, 46.0, 34.0, 54.0, 34.0], [100.0, 50.0, 66.0, 46.0, 66.0, 54.0], [50.0, 100.0, 54.0, 66.0, 46.0, 66.0], [0.0, 50.0, 34.0, 54.0, 34.0, 46.0]])]);
        add("Zahnrad", "Gear", vec![gear(), with(round(50.0, 50.0, 17.0), Subtract)]);
        add("Haus", "House", vec![poly(&[(50.0, 4.0), (100.0, 50.0), (86.0, 50.0), (86.0, 96.0), (14.0, 96.0), (14.0, 50.0), (0.0, 50.0)]), with(slab(40.0, 62.0, 20.0, 34.0), Subtract)]);
        add("Kartennadel", "Map Pin", vec![curve(&[[50.0, 0.0, 28.0, 0.0, 72.0, 0.0], [86.0, 36.0, 86.0, 16.0, 86.0, 60.0], [50.0, 100.0, 58.0, 84.0, 42.0, 84.0], [14.0, 36.0, 14.0, 60.0, 14.0, 16.0]]), with(round(50.0, 36.0, 14.0), Subtract)]);
        add("Schild", "Shield", vec![curve(&[[50.0, 0.0, 34.0, 12.0, 66.0, 12.0], [92.0, 14.0, 76.0, 14.0, 92.0, 14.0], [50.0, 100.0, 96.0, 74.0, 4.0, 74.0], [8.0, 14.0, 8.0, 14.0, 24.0, 14.0]])]);
        add("Krone", "Crown", vec![poly(&[(0.0, 20.0), (26.0, 48.0), (50.0, 8.0), (74.0, 48.0), (100.0, 20.0), (90.0, 90.0), (10.0, 90.0)])]);
        add("Banner", "Ribbon", vec![poly(&[(0.0, 30.0), (100.0, 30.0), (84.0, 50.0), (100.0, 70.0), (0.0, 70.0), (16.0, 50.0)])]);
        add("Lesezeichen", "Bookmark", vec![poly(&[(18.0, 0.0), (82.0, 0.0), (82.0, 100.0), (50.0, 74.0), (18.0, 100.0)])]);
        add("Etikett", "Tag", vec![poly(&[(0.0, 50.0), (28.0, 22.0), (100.0, 22.0), (100.0, 78.0), (28.0, 78.0)]), with(round(28.0, 50.0, 7.0), Subtract)]);
        add("Denkblase", "Thought Bubble", vec![oval(50.0, 36.0, 50.0, 34.0), with(round(24.0, 76.0, 10.0), Add), with(round(10.0, 94.0, 6.0), Add)]);
        add("Welle", "Wave", vec![curve(&[[0.0, 34.0, 0.0, 34.0, 24.0, 10.0], [50.0, 34.0, 26.0, 34.0, 74.0, 34.0], [100.0, 34.0, 76.0, 58.0, 100.0, 34.0], [100.0, 66.0, 100.0, 66.0, 76.0, 90.0], [50.0, 66.0, 74.0, 66.0, 26.0, 66.0], [0.0, 66.0, 24.0, 42.0, 0.0, 66.0]])]);
        v
    });
    &ALL
}

/// Rückt einen Pfad so, dass er bei 0 beginnt; liefert auch Breite und Höhe.
pub fn normal(path: &[SubPath]) -> Option<(Vec<SubPath>, f32, f32)> {
    let b = crate::shape::combined(path)?.bounds();
    let mut p = path.to_vec();
    map_subs(&mut p, &|q| [q[0] - b.left(), q[1] - b.top()]);
    (b.width() > 0.0 && b.height() > 0.0).then_some((p, b.width(), b.height()))
}
