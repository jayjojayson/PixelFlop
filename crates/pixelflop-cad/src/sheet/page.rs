//! Setzt ein Blatt zusammen: Rahmen, Schriftfeld, Stückliste, Ansichten und Zeichen.

use super::lines::Sort;
use super::marks::{Pad, draw, rough, wide};
use super::*;
use std::collections::BTreeMap;

/// Beschriftungen des Schriftfelds und der Stückliste, deutsch und englisch, in der Reihenfolge von [`Facts::words`].
pub const WORDS: [(&str, &str); 20] = [
    ("Titel", "Title"),
    ("Zeichnungsnummer", "Drawing number"),
    ("Maßstab", "Scale"),
    ("Blatt", "Sheet"),
    ("Format", "Size"),
    ("Datum", "Date"),
    ("Erstellt", "Drawn"),
    ("Geprüft", "Checked"),
    ("Werkstoff", "Material"),
    ("Gewicht", "Weight"),
    ("Allgemeintoleranz", "General tolerance"),
    ("Oberfläche", "Surface"),
    ("Änderung", "Revision"),
    ("Firma", "Company"),
    ("Pos.", "Item"),
    ("Menge", "Quantity"),
    ("Benennung", "Name"),
    ("Alle Maße in mm", "All dimensions in mm"),
    ("Schnitt", "Section"),
    ("Einzelheit", "Detail"),
];

/// Ein einzelnes Zeichen, etwa als Vorschau.
pub fn mark(m: &Mark, s: &Sheet, v: Option<&Shown>, facts: &Facts) -> Vec<Ink> {
    let mut out = vec![];
    if draw(m, s, v, facts, &mut out).is_err() {
        out.clear();
    }
    out
}
/// Vorschau eines Schnittverlaufs in Millimetern des Papiers.
pub fn cut_line(l: &[V2], flip: bool, h: f64, name: &str) -> Vec<Ink> {
    let mut out = vec![];
    cut(&mut Pad { ink: &mut out, of: Owner::Page, h }, l, flip, name);
    out
}
/// Fertiges Blatt und die Zeichen, deren Bezug es nicht mehr gibt.
pub fn ink(s: &Sheet, shown: &BTreeMap<u32, Arc<Shown>>, facts: &Facts) -> (Vec<Ink>, Vec<u32>) {
    let mut out = vec![];
    border(s, &mut out);
    let top = block(s, facts, &mut out);
    if s.table {
        table(s, facts, top, &mut out);
    }
    for v in &s.views {
        if let Some(x) = shown.get(&v.id) {
            view(s, v, x, facts, &mut out);
        }
    }
    let mut lost = vec![];
    for m in &s.marks {
        let from = out.len();
        if draw(m, s, shown.get(&m.view).map(|v| &**v), facts, &mut out).is_err() {
            out.truncate(from);
            lost.push(m.id);
        }
    }
    (out, lost)
}
fn border(s: &Sheet, out: &mut Vec<Ink>) {
    let [w, h] = s.setup.paper;
    let [a, b] = s.setup.inner();
    if s.setup.border == Border::None {
        return;
    }
    let mut p = Pad { ink: out, of: Owner::Page, h: 3.5 };
    p.draw(Path::rect(a, b), Pen::Frame);
    if s.setup.border == Border::Plain {
        return;
    }
    let g = 5.0;
    p.draw(Path::rect([a[0] - g, a[1] - g], [b[0] + g, b[1] + g]), Pen::Dim);
    // Felder von 50 mm, von der Mitte aus gezählt
    for k in 0..2 {
        let c = if k == 0 { w / 2.0 } else { h / 2.0 };
        let n = ((if k == 0 { w } else { h }) / 100.0).ceil() as i32;
        let (lo, hi) = (a[k], b[k]);
        let at = |x: f64, y: f64| if k == 0 { [x, y] } else { [y, x] };
        let (u, v) = (a[1 - k], b[1 - k]);
        for i in -n..=n {
            let x = c + i as f64 * 50.0;
            if x > lo + 1.0 && x < hi - 1.0 && i != 0 {
                p.line(at(x, u - g), at(x, u));
                p.line(at(x, v), at(x, v + g));
            }
        }
        // Mittenmarken
        p.draw(Path::line(at(c, u - g), at(c, u + g)), Pen::Frame);
        p.draw(Path::line(at(c, v - g), at(c, v + g)), Pen::Frame);
        let fields: Vec<f64> = (-n..n).map(|i| c + (i as f64 + 0.5) * 50.0).filter(|m| m + 25.0 > lo + 6.0 && m - 25.0 < hi - 6.0).collect();
        for (i, m) in fields.iter().enumerate() {
            let x = m.clamp(lo + 3.0, hi - 3.0);
            // Zahlen von links, Buchstaben von oben
            let t = if k == 0 { (i + 1).to_string() } else { letter(fields.len() - 1 - i) };
            for y in [u - g / 2.0, v + g / 2.0] {
                let q = at(x, y);
                p.text([q[0], q[1] - 1.25], &t, 2.5, 0.0, 0);
            }
        }
    }
}
fn letter(i: usize) -> String {
    "ABCDEFGHJKLMNPRSTUVWXYZ".chars().nth(i % 23).unwrap_or('A').to_string()
}
fn word(f: &Facts, i: usize) -> &str {
    f.words.get(i).map_or(WORDS[i].1, |s| s)
}
fn weight(f: &Facts, g: f64) -> String {
    let (v, u) = if g >= 1000.0 { (g / 1000.0, "kg") } else { (g, "g") };
    let s = crate::expr::show((v * 100.0).round() / 100.0);
    format!("{} {u}", if f.comma { s.replace('.', ",") } else { s })
}
/// Verkleinert Text, bis er in die Breite passt.
fn squeeze(text: &str, size: f64, room: f64) -> f64 {
    let w = wide(text) * size;
    if w > room { (size * room / w).max(1.0) } else { size }
}
/// Schriftfeld rechts unten. Gibt an, wie hoch es reicht.
fn block(s: &Sheet, f: &Facts, out: &mut Vec<Ink>) -> f64 {
    let [_, b] = s.setup.inner();
    let y0 = s.setup.inner()[0][1];
    let x = &s.setup.fields;
    let or = |a: &str, b: &str| if a.is_empty() { b.to_string() } else { a.to_string() };
    let title = or(&x.title, &f.title);
    let scale = scale_name(s.setup.scale);
    let sheet = format!("{}/{}", f.page[0].max(1), f.page[1].max(1));
    let date = or(&x.date, &f.date);
    let material = or(&x.material, &f.material);
    let mut p = Pad { ink: out, of: Owner::Block, h: 3.5 };
    // Beschriftung, Inhalt, Lage und Größe des Felds, Schrifthöhe
    type Cell = (usize, String, [f64; 4], f64);
    let (w, h, cells): (f64, f64, Vec<Cell>) = match s.setup.block {
        Block::None => return y0,
        Block::Full => (
            180.0,
            46.0,
            vec![
                (4, s.setup.paper_name(), [0.0, 0.0, 20.0, 9.0], 2.5),
                (3, sheet, [20.0, 0.0, 18.0, 9.0], 2.5),
                (12, x.revision.clone(), [38.0, 0.0, 22.0, 9.0], 2.5),
                (5, date, [60.0, 0.0, 30.0, 9.0], 2.5),
                (9, if f.grams > 0.0 { weight(f, f.grams) } else { String::new() }, [90.0, 0.0, 30.0, 9.0], 2.5),
                (10, x.general.clone(), [120.0, 0.0, 60.0, 9.0], 2.5),
                (6, x.author.clone(), [0.0, 9.0, 45.0, 9.0], 2.5),
                (7, x.checked.clone(), [45.0, 9.0, 45.0, 9.0], 2.5),
                (8, material, [90.0, 9.0, 55.0, 9.0], 2.5),
                (usize::MAX, String::new(), [145.0, 9.0, 35.0, 9.0], 2.5),
                (13, x.company.clone(), [0.0, 18.0, 60.0, 18.0], 3.5),
                (0, title, [60.0, 18.0, 90.0, 18.0], 5.0),
                (2, scale, [150.0, 18.0, 30.0, 18.0], 5.0),
                (1, x.number.clone(), [0.0, 36.0, 120.0, 10.0], 3.5),
                (11, x.surface.clone(), [120.0, 36.0, 60.0, 10.0], 3.5),
            ],
        ),
        Block::Small => (
            120.0,
            18.0,
            vec![
                (5, date, [0.0, 0.0, 26.0, 9.0], 2.5),
                (6, x.author.clone(), [26.0, 0.0, 34.0, 9.0], 2.5),
                (2, scale, [60.0, 0.0, 20.0, 9.0], 2.5),
                (3, sheet, [80.0, 0.0, 15.0, 9.0], 2.5),
                (usize::MAX, String::new(), [95.0, 0.0, 25.0, 9.0], 2.5),
                (0, title, [0.0, 9.0, 80.0, 9.0], 3.5),
                (1, x.number.clone(), [80.0, 9.0, 40.0, 9.0], 2.5),
            ],
        ),
    };
    let o = [b[0] - w, y0];
    p.draw(Path::rect(o, [b[0], y0 + h]), Pen::Frame);
    for (name, value, [cx, cy, cw, ch], size) in cells {
        let c = add2(o, [cx, cy]);
        p.poly(vec![[c[0], c[1] + ch], c, [c[0] + cw, c[1]]]);
        if name == usize::MAX {
            symbol(&mut p, [c[0] + cw / 2.0, c[1] + ch / 2.0], s.setup.first);
            continue;
        }
        p.text([c[0] + 1.0, c[1] + ch - 2.7], word(f, name), 1.7, 0.0, -1);
        let base = c[1] + (ch - 3.2 - size) / 2.0 + if ch > 12.0 { 0.0 } else { 0.4 };
        if name == 11 && !value.is_empty() {
            let mut q = Pad { ink: p.ink, of: Owner::Block, h: 2.0 };
            rough(&mut q, [c[0] + 24.0, c[1] + 1.2], Rough::Cut, &value);
            continue;
        }
        let size = squeeze(&value, size, cw - 2.0);
        p.text([c[0] + 1.0, base], &value, size, 0.0, -1);
    }
    p.text([o[0], y0 + h + 1.2], word(f, 17), 1.8, 0.0, -1);
    y0 + h
}
/// Kegelstumpf in der Anordnung der Ansichten.
fn symbol(p: &mut Pad, c: V2, first: bool) {
    let r = 2.6;
    let (cone, ring) = if first { ([c[0] - 5.0, c[1]], [c[0] + 5.0, c[1]]) } else { ([c[0] + 5.0, c[1]], [c[0] - 5.0, c[1]]) };
    p.draw(Path::circle(ring, r), Pen::Dim);
    p.draw(Path::circle(ring, r * 0.5), Pen::Dim);
    let l = 3.2;
    let (a, b) = (r * 0.5, r);
    p.poly(vec![[cone[0] - l, cone[1] - a], [cone[0] + l, cone[1] - b], [cone[0] + l, cone[1] + b], [cone[0] - l, cone[1] + a], [cone[0] - l, cone[1] - a]]);
    p.draw(Path::line([cone[0] - l - 1.0, c[1]], [cone[0] + l + 1.0, c[1]]), Pen::Center);
    p.draw(Path::line([ring[0] - r - 0.8, c[1]], [ring[0] + r + 0.8, c[1]]), Pen::Center);
    p.draw(Path::line([ring[0], c[1] - r - 0.8], [ring[0], c[1] + r + 0.8]), Pen::Center);
}
fn table(s: &Sheet, f: &Facts, top: f64, out: &mut Vec<Ink>) {
    let [a, b] = s.setup.inner();
    let mut p = Pad { ink: out, of: Owner::Table, h: 2.5 };
    let cols = [12.0, 16.0, 76.0, 46.0, 30.0];
    let row = 7.0;
    // Platz für den Hinweis über dem Schriftfeld
    let y0 = top + if s.setup.block == Block::None { 0.0 } else { 4.5 };
    let n = f.parts.len().min(((b[1] - y0) / row) as usize - 1);
    let w: f64 = cols.iter().sum();
    let x0 = (b[0] - w).max(a[0]);
    let h = row * (n + 1) as f64;
    p.draw(Path::rect([x0, y0], [x0 + w, y0 + h]), Pen::Frame);
    let mut x = x0;
    for c in &cols[..4] {
        x += c;
        p.line([x, y0], [x, y0 + h]);
    }
    for i in 0..=n {
        let y = y0 + i as f64 * row;
        p.draw(Path::line([x0, y + row], [x0 + w, y + row]), if i == 0 { Pen::Frame } else { Pen::Dim });
        let cells: [String; 5] = if i == 0 {
            [14, 15, 16, 8, 9].map(|k| word(f, k).to_string())
        } else {
            let t = &f.parts[i - 1];
            [i.to_string(), t.count.to_string(), t.name.clone(), t.material.clone(), weight(f, t.grams)]
        };
        let mut x = x0;
        for (c, t) in cols.iter().zip(&cells) {
            p.text([x + 1.5, y + (row - 2.5) / 2.0], t, squeeze(t, 2.5, c - 3.0), 0.0, -1);
            x += c;
        }
    }
}

/// Teil einer Strecke innerhalb eines Kreises.
fn in_circle(a: V2, b: V2, c: V2, r: f64) -> Option<(V2, V2)> {
    let (d, m) = (sub2(b, a), sub2(a, c));
    let (p, q, s) = (dot2(d, d), dot2(d, m), dot2(m, m) - r * r);
    let w = q * q - p * s;
    if w <= 0.0 || p < 1e-300 {
        return None;
    }
    let (t0, t1) = (((-q - w.sqrt()) / p).max(0.0), ((-q + w.sqrt()) / p).min(1.0));
    (t1 > t0).then(|| (lerp2(a, b, t0), lerp2(a, b, t1)))
}
/// Schneidet einen Linienzug auf einen Kreis zu.
fn trimmed(p: &Path, c: V2, r: f64) -> Vec<Path> {
    match p {
        Path::Arc { c: o, r: q, .. } if dist2(*o, c) + q <= r => return vec![p.clone()],
        Path::Arc { c: o, r: q, .. } if dist2(*o, c) > q + r || q - dist2(*o, c) > r => return vec![],
        _ => {}
    }
    let pts = p.points(r * 1e-4);
    let mut out: Vec<Vec<V2>> = vec![];
    let mut open = false;
    for w in pts.windows(2) {
        match in_circle(w[0], w[1], c, r) {
            Some((a, b)) => {
                match out.last_mut().filter(|_| open && dist2(a, w[0]) < 1e-12) {
                    Some(l) => l.push(b),
                    None => out.push(vec![a, b]),
                }
                open = dist2(b, w[1]) < 1e-12;
            }
            None => open = false,
        }
    }
    out.into_iter().map(Path::Poly).collect()
}
/// Schraffur einer Fläche: Strecken im Winkel `a` mit Abstand `step`.
pub fn hatch(loops: &[Vec<V2>], a: f64, step: f64) -> Vec<[V2; 2]> {
    let (s, c) = a.sin_cos();
    let turn = |p: V2| [p[0] * c + p[1] * s, p[1] * c - p[0] * s];
    let back = |p: V2| [p[0] * c - p[1] * s, p[0] * s + p[1] * c];
    let l: Vec<Vec<V2>> = loops.iter().map(|l| l.iter().map(|p| turn(*p)).collect()).collect();
    let ys = || l.iter().flatten().map(|p| p[1]);
    let (lo, hi) = (ys().fold(f64::INFINITY, f64::min), ys().fold(f64::NEG_INFINITY, f64::max));
    if !lo.is_finite() || step <= 0.0 || (hi - lo) / step > 20_000.0 {
        return vec![];
    }
    let mut out = vec![];
    for i in (lo / step).ceil() as i64..=(hi / step).floor() as i64 {
        // Nie genau durch eine Ecke
        let y = (i as f64 + 0.000_137) * step;
        let mut x: Vec<f64> = l.iter().flat_map(|l| l.windows(2)).filter(|w| (w[0][1] > y) != (w[1][1] > y)).map(|w| w[0][0] + (w[1][0] - w[0][0]) * (y - w[0][1]) / (w[1][1] - w[0][1])).collect();
        x.sort_by(f64::total_cmp);
        out.extend(x.chunks_exact(2).filter(|x| x[1] - x[0] > 1e-6).map(|x| [back([x[0], y]), back([x[1], y])]));
    }
    out
}
fn view(s: &Sheet, v: &View, x: &Shown, f: &Facts, out: &mut Vec<Ink>) {
    let (k, d) = s.map(v.id);
    let h = s.setup.text;
    let crop = if let Look::Detail { at, r, .. } = v.look { Some((at, r)) } else { None };
    let mut p = Pad { ink: out, of: Owner::View(v.id), h };
    let on = |q: V2| add2(mul2(q, k), d);
    let plan = matches!(s.root(v.id).map(|v| &v.look), Some(Look::Plan { .. }));
    // Im Grundriss steht statt des Türblatts sein Zeichen.
    let leaf = |b: BodyId| plan && f.signs.iter().any(|s| matches!(s, Sign::Door { body, .. } if *body == b));
    for l in x.strokes.iter().filter(|l| !leaf(l.src.body())) {
        let pen = match l.sort {
            Sort::Seen => Pen::Seen,
            Sort::Hidden if v.hidden => Pen::Hidden,
            Sort::Soft if v.soft => Pen::Soft,
            _ => continue,
        };
        match crop {
            Some((c, r)) => trimmed(&l.path, c, r).into_iter().for_each(|q| p.draw(q.mapped(k, d), pen)),
            None => p.draw(l.path.mapped(k, d), pen),
        }
    }
    // Rahmen und Scheiben sind im Grundriss zu schmal für eine Schraffur.
    for (i, loops) in x.caps.iter().filter(|c| !plan || x.state.bodies.get(c.0).is_none_or(|b| b.id.1 < crate::house::FIRST)) {
        // Benachbarte Teile bekommen verschiedene Richtungen und Abstände.
        let step = 2.5 * (1.0 + 0.4 * ((i / 2) % 3) as f64);
        let angle = if i % 2 == 0 { PI / 4.0 } else { -PI / 4.0 };
        for [a, b] in hatch(loops, angle, step / k) {
            match crop {
                Some((c, r)) => {
                    if let Some((a, b)) = in_circle(a, b, c, r) {
                        p.draw(Path::line(on(a), on(b)), Pen::Hatch);
                    }
                }
                None => p.draw(Path::line(on(a), on(b)), Pen::Hatch),
            }
        }
    }
    if plan && crop.is_none() {
        signs(&mut p, x, f, &on);
    }
    let (mut lo, mut hi) = (on(x.lo), on(x.hi));
    if let Some((c, r)) = crop {
        p.draw(Path::circle(on(c), r * k), Pen::Dim);
        (lo, hi) = (on([c[0] - r, c[1] - r]), on([c[0] + r, c[1] + r]));
    }
    // Schnittlinien und Einzelheiten, die von hier ausgehen
    for w in &s.views {
        match &w.look {
            Look::Section { of, line, flip } if *of == v.id => cut(&mut p, &line.iter().map(|q| on(*q)).collect::<Vec<_>>(), *flip, &w.label),
            Look::Detail { of, at, r } if *of == v.id => {
                p.draw(Path::circle(on(*at), r * k), Pen::Dim);
                let q = add2(on(*at), mul2([std::f64::consts::FRAC_1_SQRT_2; 2], r * k + h * 0.3));
                p.text(q, &w.label, h * 1.4, 0.0, -1);
            }
            _ => {}
        }
    }
    let own = if (k - s.setup.scale).abs() > 1e-9 { format!(" ({})", scale_name(k)) } else { String::new() };
    let title = match &v.look {
        Look::Plain { .. } | Look::Plan { .. } => format!("{}{own}", v.label),
        Look::Section { .. } => format!("{} {}–{}{own}", word(f, 18), v.label, v.label),
        Look::Detail { .. } => format!("{} {}{own}", word(f, 19), v.label),
    };
    p.text([(lo[0] + hi[0]) / 2.0, hi[1] + h * 1.2], title.trim(), h * 1.2, 0.0, 0);
}
/// Türen als Viertelkreis und Räume mit ihrer Fläche.
fn signs(p: &mut Pad, x: &Shown, f: &Facts, on: &dyn Fn(V2) -> V2) {
    let there = |b: BodyId| x.state.bodies.iter().any(|q| q.id == b);
    let flat = |v: V3| [dot(v, x.frame.x), dot(v, x.frame.y)];
    for s in &f.signs {
        match s {
            Sign::Door { body, hinge, along, out, w } if there(*body) => {
                let (c, a, b) = (x.frame.to2(*hinge), flat(*along), flat(*out));
                let arc = (0..=24).map(|i| { let (s, c2) = (PI / 48.0 * f64::from(i)).sin_cos(); on(add2(c, add2(mul2(a, c2 * w), mul2(b, s * w)))) }).collect();
                p.draw(Path::Poly(arc), Pen::Dim);
                p.draw(Path::line(on(c), on(add2(c, mul2(b, *w)))), Pen::Seen);
            }
            Sign::Room { wall, room, name } if there(*wall) => {
                let t = format!("{:.2} m²", room.area / 1e6);
                let q = on(x.frame.to2(room.at));
                p.text([q[0], q[1] - p.h / 2.0], &if f.comma { t.replace('.', ",") } else { t }, p.h, 0.0, 0);
                if !name.is_empty() {
                    p.text([q[0], q[1] + p.h], name, p.h * 1.2, 0.0, 0);
                }
            }
            _ => {}
        }
    }
}
/// Schnittverlauf mit Pfeilen in Blickrichtung.
pub(super) fn cut(p: &mut Pad, l: &[V2], flip: bool, name: &str) {
    let h = p.h;
    let n = l.len();
    if n < 2 || dist2(l[0], l[1]) < 1e-9 {
        return;
    }
    p.draw(Path::Poly(l.to_vec()), Pen::Center);
    let thick = |p: &mut Pad, a: V2, b: V2| {
        let t = (h * 1.8).min(dist2(a, b) / 2.0);
        p.draw(Path::line(a, add2(a, mul2(unit2(sub2(b, a)), t))), Pen::Cut);
    };
    for i in 0..n {
        if i > 0 {
            thick(p, l[i], l[i - 1]);
        }
        if i + 1 < n {
            thick(p, l[i], l[i + 1]);
        }
    }
    let to = sight(unit2(sub2(l[1], l[0])), flip);
    for (q, out) in [(l[0], sub2(l[0], l[1])), (l[n - 1], sub2(l[n - 1], l[n - 2]))] {
        let tail = add2(q, mul2(to, -h * 2.6));
        p.line(tail, q);
        p.arrow(q, to);
        let e = unit2(out);
        let c = add2(tail, add2(mul2(e, h * 1.1), mul2(to, h * 0.7)));
        p.text([c[0], c[1] - h * 0.7], name, h * 1.4, 0.0, 0);
    }
}

/// Einzelne Ansicht für einen Grundriss, geschnitten in der Höhe `h` über dem Fuß.
pub fn floor(setup: &mut Setup, b: &Bounds, h: f64, id: u32) -> View {
    let size = b.size().map(|v| v.max(1.0));
    let [a, z] = setup.inner();
    let low = a[1]
        + match setup.block {
            Block::Full => 52.0,
            Block::Small => 22.0,
            Block::None => 0.0,
        };
    let gap = setup.text * 14.0;
    setup.scale = SCALES.iter().copied().find(|k| k * size[0] <= z[0] - a[0] - gap && k * size[1] <= z[1] - low - gap).unwrap_or(0.002);
    let at = [(a[0] + z[0]) / 2.0, (low + z[1]) / 2.0];
    View { id, look: Look::Plan { h }, at, scale: None, tie: None, hidden: false, soft: false, label: String::new(), only: vec![] }
}
/// Wählt Maßstab und Anordnung für ein neues Blatt: Vorderansicht, Draufsicht, Seitenansicht und Schrägbild.
/// `scale` gibt den Maßstab vor.
pub fn start(setup: &mut Setup, b: &Bounds, scale: Option<f64>, mut id: impl FnMut() -> u32) -> Vec<View> {
    let [w, d, h] = b.size().map(|v| v.max(1.0));
    let [a, z] = setup.inner();
    let block = match setup.block {
        Block::Full => 52.0,
        Block::Small => 22.0,
        Block::None => 0.0,
    };
    // Abstand für Maße zwischen und neben den Ansichten
    let gap = setup.text * 7.0;
    // Reicht eine Ansicht bis ins Schriftfeld, rücken alle darüber.
    let plan = |narrow: bool| {
        let low = a[1] + if narrow { block } else { 0.0 };
        let room = [z[0] - a[0] - gap * 3.0, z[1] - low - gap * 3.0];
        let k = scale.or_else(|| SCALES.iter().copied().find(|k| k * (w + d) <= room[0] && k * (h + d) <= room[1])).unwrap_or(0.002);
        let (sx, sy) = ((z[0] - a[0] - k * (w + d)) / 3.0, (z[1] - low - k * (h + d)) / 3.0);
        (low, k, sx, sy)
    };
    let mut narrow = false;
    let (mut low, mut k, mut sx, mut sy) = plan(false);
    let foot = if setup.first { a[0] + sx + k * w } else { z[0] };
    if block > 0.0 && sy < block + gap * 0.5 && foot > z[0] - 180.0 - gap * 0.3 {
        narrow = true;
        (low, k, sx, sy) = plan(true);
    }
    setup.scale = k;
    let left = a[0] + sx + k * w / 2.0;
    let right = z[0] - sx - k * d / 2.0;
    let make = |id: u32, name: &str, at: V2, tie, hidden| {
        let [x, y] = named(name).unwrap_or([[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]);
        View { id, look: Look::Plain { x, y }, at, scale: None, tie, hidden, soft: false, label: String::new(), only: vec![] }
    };
    let front = id();
    // Unten liegt bei uns die Draufsicht, bei der anderen Anordnung oben.
    let (y_front, y_top) = if setup.first { (z[1] - sy - k * h / 2.0, low + sy + k * d / 2.0) } else { (low + sy + k * h / 2.0, z[1] - sy - k * d / 2.0) };
    let mut v = vec![
        make(front, "front", [left, y_front], None, true),
        make(id(), "top", [left, y_top], Some((front, 0)), true),
        make(id(), if setup.first { "left" } else { "right" }, [right, y_front], Some((front, 1)), true),
    ];
    // Das Schrägbild nimmt, was in seiner Ecke übrig ist.
    let foot = if setup.first && !narrow { a[1] + block } else { low };
    let across = [(w + d) * std::f64::consts::FRAC_1_SQRT_2, (w + d) * 0.409 + h * 0.817];
    let free = if setup.first { [z[0] - (left + k * w / 2.0) - gap * 1.4, y_front - k * h / 2.0 - foot - gap * 0.8] } else { [z[0] - (left + k * w / 2.0) - gap * 1.4, z[1] - (y_front + k * h / 2.0) - gap * 0.8] };
    let q = SCALES.iter().copied().find(|q| *q <= k && q * across[0] <= free[0] && q * across[1] <= free[1]);
    if let Some(q) = q {
        let y = if setup.first { foot + free[1] / 2.0 + gap * 0.3 } else { z[1] - free[1] / 2.0 - gap * 0.3 };
        let mut iso = make(id(), "iso", [z[0] - free[0] / 2.0 - gap * 0.3, y], None, false);
        iso.scale = (q != k).then_some(q);
        v.push(iso);
    }
    v
}
/// Ansicht, die neben eine andere geklappt wird. `to` zeigt auf dem Papier von der alten zur neuen.
pub fn derive(s: &Sheet, from: u32, to: V2) -> Option<(Look, Option<(u32, usize)>)> {
    let [x, y] = s.dirs(from, 0)?;
    let n = cross(x, y);
    let side = if s.setup.first { -1.0 } else { 1.0 };
    let a = angle2(to).to_degrees();
    let near = |w: f64| ((a - w + 540.0).rem_euclid(360.0) - 180.0).abs() < 25.0;
    let e = unit2(to);
    Some(if near(0.0) || near(180.0) {
        let back = mul(x, side * e[0].signum());
        (Look::Plain { x: cross(y, back), y }, Some((from, 1)))
    } else if near(90.0) || near(-90.0) {
        let back = mul(y, side * e[1].signum());
        (Look::Plain { x, y: cross(back, x) }, Some((from, 0)))
    } else {
        // Schräg: ein Bild von der Ecke her
        let back = unit(add(n, add(mul(x, e[0].signum()), mul(y, e[1].signum()))));
        let r = unit(cross(y, back));
        (Look::Plain { x: r, y: cross(back, r) }, None)
    })
}

#[cfg(test)]
mod tests {
    use super::super::marks::{Auto, marks_auto};
    use super::super::tests::{plate, view};
    use super::*;
    use crate::sheet::lines::Src;

    pub fn full() -> (Sheet, BTreeMap<u32, Arc<Shown>>, Facts) {
        let b = plate();
        let mut setup = Setup::default();
        setup.fields.surface = "Ra 3,2".into();
        setup.fields.number = "PF-0001".into();
        let mut n = 1;
        let mut all = Bounds::default();
        b.iter().for_each(|b| all.join(&b.1.bounds()));
        let views = start(&mut setup, &all, None, || {
            n += 1;
            n
        });
        let mut s = Sheet { id: 1, name: "Blatt 1".into(), setup, center: all.center(), views, marks: vec![], table: true };
        s.views.push(View { look: Look::Section { of: 3, line: vec![[-36.0, 0.0], [36.0, 0.0]], flip: false }, label: "A".into(), hidden: false, ..view(20, "top", [330.0, 250.0]) });
        s.views.push(View { look: Look::Detail { of: 20, at: [15.0, 0.0], r: 7.0 }, label: "B".into(), scale: Some(5.0), hidden: false, ..view(21, "top", [350.0, 190.0]) });
        let facts = Facts { title: "Platte".into(), date: "25.12.2026".into(), material: "Aluminium".into(), grams: 45.0, page: [1, 1], parts: vec![Item { name: "Platte".into(), count: 1, material: "Aluminium".into(), grams: 45.0, bodies: vec![BodyId(1, 0)] }], words: WORDS.iter().map(|w| w.0.into()).collect(), comma: true, ..Default::default() };
        let shown: BTreeMap<u32, Arc<Shown>> = s.views.iter().map(|v| (v.id, Arc::new(s.show(v.id, &b).unwrap()))).collect();
        let mut id = 100;
        for (v, what) in [(2, Auto::Size), (3, Auto::Size), (3, Auto::Middle), (3, Auto::Holes), (20, Auto::Middle), (5, Auto::Balloons)] {
            let Some(x) = shown.get(&v) else { continue };
            for (at, what) in marks_auto(&s, v, x, &facts, what) {
                id += 1;
                s.marks.push(Mark { id, view: v, at, what });
            }
        }
        (s, shown, facts)
    }
    #[test]
    fn whole_sheet() {
        let (mut s, shown, facts) = full();
        assert_eq!(s.setup.scale, 2.0);
        assert_eq!(s.views.len(), 6, "{:?}", s.views);
        let count = |f: fn(&What) -> bool| s.marks.iter().filter(|m| f(&m.what)).count();
        assert_eq!(count(|w| matches!(w, What::Length { .. })), 4);
        assert_eq!(count(|w| matches!(w, What::Cross { .. })), 2);
        assert_eq!(count(|w| matches!(w, What::Round { .. })), 2);
        assert_eq!(count(|w| matches!(w, What::Balloon { .. })), 1);
        // Noch einmal kommt nichts dazu.
        assert!(marks_auto(&s, 3, &shown[&3], &facts, Auto::Middle).is_empty());
        // Von jedem Zeichen eines dazu
        let v = &shown[&2];
        let edges: Vec<EdgeRef> = v.strokes.iter().filter(|x| x.sort == Sort::Seen).filter_map(|x| if let Src::Edge(b, i) = x.src { let s = &v.state.body(b).unwrap().solid; Some(EdgeRef::to(b, s, &s.edges()[i])) } else { None }).collect();
        let flat = |e: &&EdgeRef| v.line(e).is_ok_and(|l| (l[0][1] - l[1][1]).abs() < 1e-6);
        let (e, up) = (*edges.iter().find(flat).unwrap(), *edges.iter().find(|e| !flat(e)).unwrap());
        let on = |t: f64| Spot::On(e, t);
        let more = [
            What::Angle { a: e, b: up, text: Text::default() },
            What::Rough { to: on(0.3), sort: Rough::Cut, text: "Ra 0,8".into() },
            What::Weld { to: on(0.7), seam: Seam::Fillet, size: "a4".into(), long: "20".into(), tail: "111".into(), both: false, around: true, site: true },
            What::Shape { to: on(0.5), sort: Geo::Position, value: "0,05".into(), round: true, datums: vec!["A".into(), "B".into()] },
            What::Datum { to: on(0.9), letter: "A".into() },
            What::Note { to: Some(on(0.2)), text: "Kanten gebrochen\n0,5 × 45°".into() },
            What::Length { a: on(0.0), b: on(1.0), way: Way::Along, round: false, text: Text { tol: Tol::Limits(0.1, -0.2), ..Default::default() } },
        ];
        let at = [[-45.0, 0.0], [-20.0, 24.0], [30.0, 30.0], [8.0, -32.0], [48.0, -14.0], [-40.0, -34.0], [0.0, 18.0]];
        for (i, (what, at)) in more.into_iter().zip(at).enumerate() {
            s.marks.push(Mark { id: 200 + i as u32, view: 2, at, what });
        }
        let (all, lost) = ink(&s, &shown, &facts);
        assert_eq!(lost, Vec::<u32>::new());
        let text = |t: &str| all.iter().any(|i| matches!(&i.shape, Shape::Text { text, .. } if text == t));
        for t in ["60", "30", "10", "⌀10", "⌀8", "90°", "Schnitt A–A", "Einzelheit B (5:1)", "PF-0001", "A3", "2:1", "+0,1", "−0,2", "45 g"] {
            assert!(text(t), "{t} fehlt: {:?}", all.iter().filter_map(|i| if let Shape::Text { text, .. } = &i.shape { Some(text) } else { None }).collect::<Vec<_>>());
        }
        // Nichts ragt über das Papier.
        for i in &all {
            if let Shape::Line(p, _) = &i.shape {
                assert!(p.points(0.1).iter().all(|p| p[0] > 0.0 && p[1] > 0.0 && p[0] < 420.0 && p[1] < 297.0), "{i:?}");
            }
        }
        let svg = super::super::out::svg(&s, &all);
        let pdf = super::super::out::pdf(&[(&s, all.clone()), (&s, all.clone())]).unwrap();
        let dxf = super::super::out::dxf(&s, &all);
        roxmltree::Document::parse(&svg).unwrap();
        assert!(pdf.starts_with(b"%PDF") && dxf.contains("%%c10") && dxf.matches("\nCIRCLE\n").count() > 3);
        if let Ok(d) = std::env::var("PIXELFLOP_SHOTS") {
            for (n, b) in [("blatt.svg", svg.as_bytes()), ("blatt.pdf", &pdf), ("blatt.dxf", dxf.as_bytes())] {
                std::fs::write(std::path::Path::new(&d).join(n), b).unwrap();
            }
        }
        // Verschwindet der Bezug, meldet das Blatt es.
        s.marks[0].what = What::Cross { edge: up };
        assert_eq!(ink(&s, &shown, &facts).1, [s.marks[0].id]);
    }
    #[test]
    fn views_fold_out_from_each_other() {
        let mut s = super::super::tests::sheet();
        s.views = vec![view(2, "front", [100.0, 100.0])];
        let dir = |s: &Sheet, to: V2| {
            let Some((Look::Plain { x, y }, tie)) = derive(s, 2, to) else { panic!() };
            (cross(x, y).map(|v| (v * 100.0).round() / 100.0 + 0.0), y.map(|v| v.round() + 0.0), tie)
        };
        // Europäisch: rechts steht die Ansicht von links, unten die von oben.
        assert_eq!(dir(&s, [1.0, 0.0]), ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Some((2, 1))));
        assert_eq!(dir(&s, [0.0, -1.0]), ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], Some((2, 0))));
        s.setup.first = false;
        assert_eq!(dir(&s, [1.0, 0.0]).0, [1.0, 0.0, 0.0]);
        assert_eq!(dir(&s, [0.0, 1.0]), ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], Some((2, 0))));
        assert_eq!(dir(&s, [1.0, 1.0]).0, [0.58, -0.58, 0.58]);
        // Hochkant auf A4 mit großen und kleinen Teilen
        for size in [3.0, 80.0, 900.0] {
            let mut set = Setup { paper: [210.0, 297.0], ..Default::default() };
            let mut b = Bounds::default();
            b.add([0.0; 3]);
            b.add([size, size * 0.6, size * 0.8]);
            let mut n = 0;
            let v = start(&mut set, &b, None, || {
                n += 1;
                n
            });
            assert!(v.len() >= 3 && set.scale * size < 150.0 && set.scale * size > 15.0, "{} {}", size, set.scale);
        }
    }
}
