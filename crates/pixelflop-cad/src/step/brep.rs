//! Liest BREP-Textdateien und Projekte von FreeCAD, die solche Dateien enthalten.

use super::build::Build;
use super::curve::Curve;
use super::read::Piece;
use super::skin::Skin;
use crate::Error;
use crate::math::*;
use std::collections::{HashMap, HashSet};

/// Wörter der Datei. Nummern und Angaben zur Glätte stehen manchmal ohne Abstand.
struct Words<'a> {
    w: Vec<&'a str>,
    i: usize,
}
impl<'a> Words<'a> {
    fn new(s: &'a str) -> Self {
        let mut w = vec![];
        for x in s.split_ascii_whitespace() {
            match x.find(['C', 'G']).filter(|i| *i > 0 && x[..*i].bytes().all(|c| c.is_ascii_digit())) {
                Some(i) => w.extend([&x[..i], &x[i..]]),
                None => w.push(x),
            }
        }
        Words { w, i: 0 }
    }
    fn word(&mut self) -> Option<&'a str> {
        self.i += 1;
        self.w.get(self.i - 1).copied()
    }
    fn num(&mut self) -> Option<f64> {
        self.word()?.parse().ok().filter(|v: &f64| v.is_finite())
    }
    fn int(&mut self) -> Option<i64> {
        self.word()?.parse().ok()
    }
    /// Zahl von Einträgen, die in der Datei noch Platz haben muss.
    fn count(&mut self) -> Option<usize> {
        usize::try_from(self.int()?).ok().filter(|n| *n <= self.w.len())
    }
    fn v3(&mut self) -> Option<V3> {
        Some([self.num()?, self.num()?, self.num()?])
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        self.i += n;
        (self.i <= self.w.len()).then_some(())
    }
    /// Springt hinter eine Überschrift und liest die Zahl dahinter.
    fn section(&mut self, n: &str) -> Option<usize> {
        self.i += self.w[self.i.min(self.w.len())..].iter().position(|w| *w == n)? + 1;
        self.count()
    }
    fn knots(&mut self, n: usize) -> Option<Vec<f64>> {
        let mut k = vec![];
        for _ in 0..n {
            let v = self.num()?;
            k.extend(std::iter::repeat_n(v, self.count()?.min(64)));
        }
        Some(k)
    }
    fn curve(&mut self, deep: usize) -> Option<Option<Curve>> {
        if deep > 8 {
            return None;
        }
        let pole = |s: &mut Self, r: bool| Some((s.v3()?, if r { s.num()? } else { 1.0 }));
        let round = |s: &mut Self| Some((s.v3()?, s.v3()?, s.v3()?, s.v3()?));
        Some(match self.int()? {
            1 => Some(Curve::Line { o: self.v3()?, d: self.v3()? }),
            2 => {
                let (c, _, x, y) = round(self)?;
                let r = self.num()?;
                Some(Curve::Round { c, x: mul(x, r), y: mul(y, r) })
            }
            3 => {
                let (c, _, x, y) = round(self)?;
                Some(Curve::Round { c, x: mul(x, self.num()?), y: mul(y, self.num()?) })
            }
            4 => {
                // Parabel als Spline zweiten Grades über einen weiten Bereich
                let (c, _, x, y) = round(self)?;
                let f = self.num()?;
                let w = 200.0 * f.max(1.0);
                let at = |t: f64| mad(mad(c, x, t * t / (4.0 * f)), y, t);
                let (a, b) = (at(-w), at(w));
                let m = mad(c, x, -w * w / (4.0 * f));
                Some(Curve::Spline { deg: 2, k: vec![-w, -w, -w, w, w, w], p: vec![a, m, b], w: vec![1.0; 3] })
            }
            5 => {
                round(self)?;
                self.skip(2)?;
                None
            }
            6 => {
                let r = self.int()? == 1;
                let deg = self.count()?;
                let (p, w): (Vec<V3>, Vec<f64>) = (0..=deg).map(|_| pole(self, r)).collect::<Option<Vec<_>>>()?.into_iter().unzip();
                let k = [vec![0.0; deg + 1], vec![1.0; deg + 1]].concat();
                spline(deg, k, p, w)
            }
            7 => {
                let r = self.int()? == 1;
                self.int()?;
                let (deg, n, m) = (self.count()?, self.count()?, self.count()?);
                let (p, w): (Vec<V3>, Vec<f64>) = (0..n).map(|_| pole(self, r)).collect::<Option<Vec<_>>>()?.into_iter().unzip();
                let k = self.knots(m)?;
                spline(deg, k, p, w)
            }
            8 => {
                self.skip(2)?;
                self.curve(deep + 1)?
            }
            9 => {
                self.skip(4)?;
                self.curve(deep + 1)?;
                None
            }
            _ => return None,
        })
    }
    /// Fläche und ob ihre Außenseite anders liegt als bei der gelesenen Form.
    fn skin(&mut self, deep: usize) -> Option<Option<(Skin, bool)>> {
        if deep > 8 {
            return None;
        }
        let kind = self.int()?;
        if (1..=5).contains(&kind) {
            let (o, z, x, y) = (self.v3()?, self.v3()?, self.v3()?, self.v3()?);
            let f = Frame { o, x, y };
            let turned = kind > 1 && dot(cross(x, y), z) < 0.0;
            let s = match kind {
                1 => Skin::Plane(f),
                2 => Skin::Cylinder(f, self.num()?),
                3 => {
                    let (r, a) = (self.num()?, self.num()?);
                    let t = a.tan();
                    // Der Radius wächst entlang der eigenen Normale des Rahmens.
                    let y = if (dot(cross(x, y), z) < 0.0) != (t < 0.0) { mul(y, -1.0) } else { y };
                    let f = Frame { o, x, y };
                    Skin::Cone(Frame { o: mad(o, f.n(), -r / t.abs()), ..f }, t.abs())
                }
                4 => Skin::Sphere(f, self.num()?),
                _ => Skin::Torus(f, self.num()?, self.num()?),
            };
            return Some(Some((s, turned)));
        }
        Some(match kind {
            6 => {
                let d = self.v3()?;
                self.curve(0)?.map(|c| (Skin::Pull(c, d), false))
            }
            7 => {
                let (o, z) = (self.v3()?, self.v3()?);
                self.curve(0)?.map(|c| (Skin::Spin(c, Frame::on(o, z)), false))
            }
            8 | 9 => {
                let rational = self.int()? == 1;
                let rational = self.int()? == 1 || rational;
                if kind == 9 {
                    self.skip(2)?;
                }
                let deg = [self.count()?, self.count()?];
                let (n, m) = if kind == 9 { ([self.count()?, self.count()?], [self.count()?, self.count()?]) } else { (deg.map(|d| d + 1), [0; 2]) };
                if n[0].checked_mul(n[1])? > self.w.len() {
                    return None;
                }
                let (mut p, mut w) = (vec![], vec![]);
                for _ in 0..n[0] * n[1] {
                    p.push(self.v3()?);
                    w.push(if rational { self.num()? } else { 1.0 });
                }
                let k = if kind == 9 { [self.knots(m[0])?, self.knots(m[1])?] } else { deg.map(|d| [vec![0.0; d + 1], vec![1.0; d + 1]].concat()) };
                Skin::checked(deg, k, n, p, w).map(|s| (s, false))
            }
            10 => {
                self.skip(4)?;
                self.skin(deep + 1)?
            }
            11 => {
                self.skip(1)?;
                self.skin(deep + 1)?;
                None
            }
            _ => return None,
        })
    }
}
fn spline(deg: usize, k: Vec<f64>, p: Vec<V3>, w: Vec<f64>) -> Option<Curve> {
    (deg > 0 && p.len() > deg && k.len() == p.len() + deg + 1 && w.iter().all(|w| *w > 0.0)).then_some(Curve::Spline { deg, k, p, w })
}

/// Verweis auf eine Form: umgekehrt, Nummer, Lage.
type Sub = (bool, usize, Map);
enum Kind {
    Corner(V3),
    /// Kurve und ihre Lage; ohne Ausdehnung an Polen
    Edge(Option<(usize, Map)>, bool),
    Face(usize, Map),
    Wire,
    Shell,
    Solid,
    Group,
}
struct Shape {
    kind: Kind,
    kids: Vec<Sub>,
}
struct File {
    curves: Vec<Option<Curve>>,
    skins: Vec<Option<(Skin, bool)>>,
    shapes: Vec<Shape>,
    top: Sub,
}
fn parse(s: &str) -> Option<File> {
    let at = s.find("CASCADE Topology V")?;
    let new = !s[at..].starts_with("CASCADE Topology V1");
    let mut w = Words::new(&s[at..]);
    let mut maps = vec![Map::ONE];
    for _ in 0..w.section("Locations")? {
        let m = if w.int()? == 1 {
            let mut r = [[0.0; 4]; 3];
            for r in r.iter_mut().flatten() {
                *r = w.num()?;
            }
            Map { c: [0, 1, 2].map(|j| [r[0][j], r[1][j], r[2][j]]), t: [r[0][3], r[1][3], r[2][3]] }
        } else {
            let mut m = Map::ONE;
            loop {
                let i = w.count()?;
                if i == 0 {
                    break;
                }
                let (l, n) = (*maps.get(i)?, w.int()?);
                let l = if n < 0 { l.back() } else { l };
                for _ in 0..n.unsigned_abs().min(1000) {
                    m = l.then(&m);
                }
            }
            m
        };
        maps.push(m);
    }
    let n = w.section("Curves")?;
    let curves = (0..n).map(|_| w.curve(0)).collect::<Option<Vec<_>>>()?;
    let n = w.section("Surfaces")?;
    let skins = (0..n).map(|_| w.skin(0)).collect::<Option<Vec<_>>>()?;
    let n = w.section("TShapes")?;
    let sub = |w: &mut Words, x: &str| -> Option<Sub> {
        let (way, i) = x.split_at_checked(1)?;
        let i = n.checked_sub(i.parse().ok()?)?;
        Some((way == "-", i, *maps.get(w.count()?)?))
    };
    let mut shapes: Vec<Shape> = vec![];
    for _ in 0..n {
        let kind = match w.word()? {
            "Ve" => {
                w.skip(1)?;
                let p = w.v3()?;
                loop {
                    w.num()?;
                    match w.int()? {
                        0 => break,
                        1 => w.skip(2)?,
                        _ => w.skip(3)?,
                    }
                }
                Kind::Corner(p)
            }
            "Ed" => {
                w.skip(3)?;
                let flat = w.int()? == 1;
                let mut c = None;
                loop {
                    match w.int()? {
                        0 => break,
                        1 => {
                            let (i, l) = (w.count()?, *maps.get(w.count()?)?);
                            w.skip(2)?;
                            c = i.checked_sub(1).map(|i| (i, l));
                        }
                        2 => w.skip(if new { 9 } else { 5 })?,
                        3 => w.skip(if new { 11 } else { 7 })?,
                        4 => w.skip(5)?,
                        5 => w.skip(2)?,
                        6 => w.skip(3)?,
                        7 => w.skip(4)?,
                        _ => return None,
                    }
                }
                Kind::Edge(c, flat)
            }
            "Fa" => {
                w.skip(2)?;
                let (i, l) = (w.count()?, *maps.get(w.count()?)?);
                if w.w.get(w.i) == Some(&"2") {
                    w.skip(2)?;
                }
                Kind::Face(i, l)
            }
            "Wi" => Kind::Wire,
            "Sh" => Kind::Shell,
            "So" => Kind::Solid,
            "CS" | "Co" => Kind::Group,
            _ => return None,
        };
        w.skip(1)?;
        let mut kids = vec![];
        loop {
            let x = w.word()?;
            if x == "*" {
                break;
            }
            let s = sub(&mut w, x)?;
            // Verwiesen wird nur auf schon Gelesenes, Kreise sind damit ausgeschlossen.
            if s.1 >= shapes.len() {
                return None;
            }
            kids.push(s);
        }
        shapes.push(Shape { kind, kids });
    }
    let x = w.word()?;
    let top = sub(&mut w, x)?;
    (top.1 < shapes.len()).then_some(File { curves, skins, shapes, top })
}

type Key = (usize, [i64; 12]);
fn key(i: usize, m: &Map) -> Key {
    let v = [m.c[0], m.c[1], m.c[2], m.t];
    (i, std::array::from_fn(|k| (v[k / 3][k % 3] * 1e7).round() as i64))
}
struct Make<'a> {
    f: &'a File,
    b: Build,
    seen: HashMap<Key, u32>,
    solids: Vec<Vec<Vec<(u32, bool)>>>,
    loose: Vec<(u32, bool)>,
    left: usize,
}
impl Make<'_> {
    fn corner(&mut self, i: usize, m: &Map) -> Option<u32> {
        let Kind::Corner(p) = self.f.shapes[i].kind else { return None };
        let b = &mut self.b;
        Some(*self.seen.entry(key(i, m)).or_insert_with(|| b.corner(m.at(p))))
    }
    fn edge(&mut self, i: usize, m: &Map) -> Option<u32> {
        if let Some(e) = self.seen.get(&key(i, m)) {
            return Some(*e);
        }
        let s = &self.f.shapes[i];
        let Kind::Edge(c, false) = &s.kind else { return None };
        let end = |back: bool| s.kids.iter().find(|k| k.0 == back);
        let (a, b) = (end(false).or(s.kids.first())?, end(true).or(s.kids.last())?);
        let (a, b) = (self.corner(a.1, &a.2.then(m))?, self.corner(b.1, &b.2.then(m))?);
        // Ohne lesbare Kurve gilt die Kante als gerade.
        let c = c.as_ref().and_then(|(i, l)| Some(self.f.curves.get(*i)?.as_ref()?.mapped(&l.then(m)))).unwrap_or(Curve::Line { o: [0.0; 3], d: [1.0, 0.0, 0.0] });
        let e = self.b.edge(c, a, b);
        self.seen.insert(key(i, m), e);
        Some(e)
    }
    fn face(&mut self, i: usize, m: &Map) -> Option<u32> {
        let s = &self.f.shapes[i];
        let Kind::Face(k, l) = &s.kind else { return None };
        let l = l.then(m);
        let skin = k.checked_sub(1).and_then(|k| self.f.skins.get(k)?.as_ref()).and_then(|(s, t)| Some((s.mapped(&l)?, *t)));
        let mut turned = skin.as_ref().is_some_and(|s| s.1 != s.0.keeps(&l));
        let skin = skin.map(|s| s.0.simple(&mut turned));
        let mut loops = vec![];
        for w in &s.kids {
            let to = w.2.then(m);
            let mut list: Vec<(u32, bool)> = vec![];
            for e in &self.f.shapes[w.1].kids {
                if let Some(id) = self.edge(e.1, &e.2.then(&to)) {
                    list.push((id, e.0 == w.0));
                }
            }
            if w.0 {
                list.reverse();
            }
            loops.push(self.b.ordered(list));
        }
        loops.retain(|l| !l.is_empty());
        Some(self.b.face(skin, loops, !turned))
    }
    fn faces(&mut self, i: usize, back: bool, m: &Map, out: &mut Vec<(u32, bool)>) {
        for k in &self.f.shapes[i].kids {
            if let Some(f) = self.face(k.1, &k.2.then(m)) {
                out.push((f, k.0 != back));
            }
        }
    }
    fn walk(&mut self, (back, i, l): Sub, m: &Map) {
        self.left = self.left.saturating_sub(1);
        if self.left == 0 {
            return;
        }
        let m = l.then(m);
        match self.f.shapes[i].kind {
            Kind::Group => self.f.shapes[i].kids.iter().for_each(|k| self.walk(*k, &m)),
            Kind::Solid => {
                let mut shells = vec![];
                for k in &self.f.shapes[i].kids {
                    let mut l = vec![];
                    self.faces(k.1, k.0, &k.2.then(&m), &mut l);
                    shells.push(l);
                }
                self.solids.push(shells);
            }
            Kind::Shell => {
                let mut l = vec![];
                self.faces(i, back, &m, &mut l);
                self.loose.extend(l);
            }
            Kind::Face(..) => {
                if let Some(f) = self.face(i, &m) {
                    self.loose.push((f, back));
                }
            }
            _ => {}
        }
    }
}

/// Alle Körper und Flächen einer Datei; die Einheit ist immer Millimeter.
pub fn read(d: &[u8], feat: u32) -> Result<Vec<Piece>, Error> {
    if d.starts_with(b"Open CASCADE Topology V") || d.windows(23).take(200).any(|w| w == b"Open CASCADE Topology V") {
        return Err(Error::Format);
    }
    let f = parse(&String::from_utf8_lossy(d)).ok_or(Error::Damaged)?;
    let mut m = Make { f: &f, b: Build::new(1e-6), seen: HashMap::new(), solids: vec![], loose: vec![], left: 200_000 };
    m.walk(f.top, &Map::ONE);
    let mut out = vec![];
    for s in &m.solids {
        // Die äußere Hülle ist die größte.
        let mut s = s.clone();
        let far = |l: &Vec<(u32, bool)>| m.b.solid(std::slice::from_ref(l), 1.0, feat).map_or(0.0, |s| len(s.0.bounds().size()));
        if s.len() > 1 {
            let i = (0..s.len()).max_by(|a, b| far(&s[*a]).total_cmp(&far(&s[*b]))).unwrap_or(0);
            s.swap(0, i);
        }
        if let Ok((solid, mended)) = m.b.solid(&s, 1.0, feat) {
            out.push(Piece { name: String::new(), solid, color: None, mended });
        }
    }
    out.extend(m.b.loose(&m.loose, 1.0, feat).into_iter().map(|(_, solid, mended)| Piece { name: String::new(), solid, color: None, mended }));
    if out.is_empty() { Err(Error::Empty) } else { Ok(out) }
}

/// Liest die sichtbaren Körper eines FreeCAD-Projekts.
pub fn fcstd(d: &[u8], feat: u32) -> Result<Vec<Piece>, Error> {
    let z = pixelflop_core::io::zip::Archive::open(d).map_err(|_| Error::Damaged)?;
    let text = |n: &str| z.get(n).map(|b| String::from_utf8_lossy(&b).into_owned());
    let main = text("Document.xml").ok_or(Error::Damaged)?;
    let main = roxmltree::Document::parse(&main).map_err(|_| Error::Damaged)?;
    let named = |n: &roxmltree::Node, t: &str| n.has_tag_name(t) && n.attribute("name").is_some();
    let prop = |o: roxmltree::Node, n: &str, child: &str, a: &str| -> Option<String> {
        let p = o.descendants().find(|p| p.has_tag_name("Property") && p.attribute("name") == Some(n))?;
        p.descendants().find(|c| c.has_tag_name(child)).and_then(|c| c.attribute(a)).map(Into::into)
    };
    let mut hidden = HashSet::new();
    let gui = text("GuiDocument.xml").unwrap_or_default();
    if let Ok(g) = roxmltree::Document::parse(&gui) {
        for v in g.descendants().filter(|n| named(n, "ViewProvider")) {
            if prop(v, "Visibility", "Bool", "value").as_deref() == Some("false") {
                hidden.extend(v.attribute("name").map(str::to_string));
            }
        }
    }
    let kinds: HashMap<&str, &str> = main.descendants().filter(|n| n.has_tag_name("Object")).filter_map(|n| Some((n.attribute("name")?, n.attribute("type")?))).collect();
    let body = |n: &str| kinds.get(n).is_some_and(|k| *k == "PartDesign::Body");
    let any = kinds.keys().any(|k| body(k));
    let mut out = vec![];
    for o in main.descendants().filter(|n| n.has_tag_name("Object") && n.has_children()) {
        let Some(n) = o.attribute("name") else { continue };
        // Die Schritte im Inneren eines Körpers wiederholen nur seine Form.
        let step = any && !body(n) && kinds.get(n).is_some_and(|k| k.starts_with("PartDesign::"));
        if hidden.contains(n) || step || kinds.get(n).is_some_and(|k| k.starts_with("Sketcher::")) {
            continue;
        }
        let Some(file) = prop(o, "Shape", "Part", "file").filter(|f| !f.is_empty()) else { continue };
        let Some(b) = z.get(&file) else { continue };
        let label = prop(o, "Label", "String", "value").unwrap_or_else(|| n.into());
        if let Ok(l) = read(&b, feat) {
            out.extend(l.into_iter().map(|p| Piece { name: label.clone(), ..p }));
        }
    }
    if out.is_empty() { Err(Error::Empty) } else { Ok(out) }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Zylinder mit Radius 5 und Höhe 10, einmal so und einmal gespiegelt daneben.
    fn drum() -> String {
        let f = "0101000";
        let ve = |z: i32| format!("Ve\n1e-07\n5 0 {z}\n0 0\n\n{f}\n*\n");
        let ed = |c: i32, r: &str, a: &str, b: &str| format!("Ed\n 1e-07 1 1 0\n1  {c} 0 {r}\n2  1 1 0 {r}\n0\n\n{f}\n+{a} 0 -{b} 0 *\n");
        let up = "0 0 1 1 0 0 0 1 0";
        [
            "\nCASCADE Topology V1, (c) Matra-Datavision\nLocations 2\n1\n-1 0 0 30\n0 1 0 0\n0 0 1 0\n2  1 2 0\nCurve2ds 1\n1 0 0 1 0\nCurves 3\n1 5 0 0 0 0 1\n".into(),
            format!("2 0 0 0 {up} 5\n2 0 0 10 {up} 5\nPolygon3D 0\nPolygonOnTriangulations 0\nSurfaces 3\n1 0 0 0 {up}\n1 0 0 10 {up}\n2 0 0 0 {up} 5\nTriangulations 0\n\nTShapes 14\n"),
            ve(0),
            ve(10),
            ed(1, "0 10", "14", "13"),
            ed(2, "0 6.283185307179586", "14", "14"),
            ed(3, "0 6.283185307179586", "13", "13"),
            format!("Wi\n\n{f}\n+11 0 *\nWi\n\n{f}\n+10 0 *\nWi\n\n{f}\n+11 0 +12 0 -10 0 -12 0 *\n"),
            format!("Fa\n0  1e-07 1 0\n\n{f}\n+9 0 *\nFa\n0  1e-07 2 0\n\n{f}\n+8 0 *\nFa\n0  1e-07 3 0\n\n{f}\n+7 0 *\n"),
            format!("Sh\n\n{f}\n-6 0 +5 0 +4 0 *\nSo\n\n{f}\n+3 0 *\nCo\n\n{f}\n+2 0 -2 1 *\n\n+1 0\n"),
        ]
        .concat()
    }
    #[test]
    fn a_drum_and_its_mirror_image() {
        let l = read(drum().as_bytes(), 1).unwrap();
        assert_eq!(l.len(), 2);
        for (p, x) in l.iter().zip([0.0, 30.0]) {
            let m = p.solid.mass();
            assert!((m.volume - std::f64::consts::PI * 250.0).abs() < 4.0, "{}", m.volume);
            assert!(dist(m.center, [x, 0.0, 5.0]) < 0.01 && !p.mended && p.solid.faces.len() == 3, "{:?}", m.center);
        }
        assert!(matches!(read(b"Open CASCADE Topology V4 (c)", 1), Err(Error::Format)));
        assert!(matches!(read(&drum().as_bytes()[..900], 1), Err(Error::Damaged)));
    }
}
