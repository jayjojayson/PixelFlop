//! Leiterplatten aus Platinenprogrammen: IDF 3 (`.emn` mit `.emp`) und KiCad (`.kicad_pcb`).

use crate::Error;
use crate::make::{Loop, Region, Trace, prism};
use crate::math::*;
use crate::solid::{Solid, unite};
use crate::step::Piece;
use std::collections::HashMap;
use std::sync::Arc;

/// Platz in [`crate::model::MATERIALS`].
pub const MATERIAL: usize = 17;
/// Mehr einzelne Körper machen ein Modell unhandlich; darüber werden die Bauteile je Seite zusammengefasst.
const MOST: usize = 150;

/// Linie oder Bogen eines Umrisses.
#[derive(Clone, Copy, Debug)]
enum Seg {
    Line(V2, V2),
    /// Mitte, Anfang und Winkel im Bogenmaß, positiv gegen den Uhrzeigersinn.
    Arc(V2, V2, f64),
}
impl Seg {
    fn ends(&self) -> [V2; 2] {
        match *self {
            Seg::Line(a, b) => [a, b],
            Seg::Arc(c, a, w) => [a, add2(c, turned(sub2(a, c), w))],
        }
    }
    /// Ecken eines Kastens um den Abschnitt; Bögen zählen als ganzer Kreis, wenn sie weiter als 180° reichen.
    fn corners(&self) -> [V2; 2] {
        match *self {
            Seg::Arc(c, a, w) if w.abs() > std::f64::consts::PI + 1e-6 => {
                let r = crate::math::dist2(a, c);
                [sub2(c, [r, r]), add2(c, [r, r])]
            }
            _ => self.ends(),
        }
    }
    fn back(&self) -> Seg {
        match *self {
            Seg::Line(a, b) => Seg::Line(b, a),
            Seg::Arc(c, _, w) => Seg::Arc(c, self.ends()[1], -w),
        }
    }
    /// Durch drei Punkte; liegen sie auf einer Geraden, wird es eine Linie.
    fn through(a: V2, m: V2, b: V2) -> Seg {
        let (u, v) = (sub2(m, a), sub2(b, a));
        let d = 2.0 * cross2(u, v);
        if d.abs() < 1e-9 {
            return Seg::Line(a, b);
        }
        let (p, q) = (dot2(u, u), dot2(v, v));
        let c = add2(a, [(v[1] * p - u[1] * q) / d, (u[0] * q - v[0] * p) / d]);
        let ang = |p: V2| (p[1] - c[1]).atan2(p[0] - c[0]);
        let full = std::f64::consts::TAU;
        let w = (ang(b) - ang(a)).rem_euclid(full);
        // Der mittlere Punkt entscheidet, welcher der beiden Bögen gemeint ist.
        Seg::Arc(c, a, if (ang(m) - ang(a)).rem_euclid(full) < w { w } else { w - full })
    }
}
fn turned(v: V2, a: f64) -> V2 {
    let (s, c) = a.sin_cos();
    [v[0] * c - v[1] * s, v[0] * s + v[1] * c]
}
/// Setzt lose Linien zu geschlossenen Rändern zusammen; was offen bleibt, fällt weg.
fn chained(mut rest: Vec<Seg>) -> Vec<Loop> {
    const NEAR: f64 = 0.05;
    let mut out = vec![];
    while let Some(first) = rest.pop() {
        let mut run = vec![first];
        let start = first.ends()[0];
        let mut end = first.ends()[1];
        while dist2(start, end) > NEAR {
            let near = |s: &Seg| s.ends().map(|p| dist2(p, end)).into_iter().fold(f64::MAX, f64::min);
            let Some(i) = (0..rest.len()).min_by(|a, b| near(&rest[*a]).total_cmp(&near(&rest[*b]))).filter(|i| near(&rest[*i]) < NEAR) else { break };
            let s = rest.swap_remove(i);
            let s = if dist2(s.ends()[0], end) <= dist2(s.ends()[1], end) { s } else { s.back() };
            end = s.ends()[1];
            run.push(s);
        }
        if dist2(start, end) <= NEAR {
            out.extend(ring(&run));
        }
    }
    out
}
fn ring(run: &[Seg]) -> Option<Loop> {
    let mut l = Loop::default();
    for (i, s) in run.iter().enumerate() {
        match *s {
            Seg::Line(a, b) if dist2(a, b) < 1e-6 => {}
            Seg::Line(a, _) => {
                l.pts.push(a);
                l.src.push((i as u32, Trace::Line));
            }
            Seg::Arc(c, a, w) => {
                let r = dist2(a, c);
                let n = ((w.abs() / std::f64::consts::TAU * segments(r) as f64).ceil() as usize).max(2);
                for k in 0..n {
                    l.pts.push(add2(c, turned(sub2(a, c), w * k as f64 / n as f64)));
                    l.src.push((i as u32, Trace::Arc { c, r }));
                }
            }
        }
    }
    (l.pts.len() > 2 && l.area().abs() > 1e-4).then_some(l)
}
/// Bauteil auf der Platte: Umriss von oben gesehen und Höhe über der Platte.
struct Chip {
    name: String,
    shape: Loop,
    /// Beginn und Ende über der Oberfläche der Platte.
    z: [f64; 2],
    under: bool,
    color: [u8; 3],
}
pub struct Board {
    name: String,
    t: f64,
    outline: Vec<Loop>,
    /// Mitte und Durchmesser.
    drills: Vec<(V2, f64)>,
    chips: Vec<Chip>,
}
impl Board {
    /// Platte zuerst, danach die Bauteile. Die linke untere Ecke liegt im Ursprung, die Unterseite auf der Ebene.
    pub fn solids(&self) -> Result<Vec<Piece>, Error> {
        if !(self.t > 0.0 && self.t.is_finite()) {
            return Err(Error::Damaged);
        }
        let mut rims = self.outline.clone();
        rims.sort_by(|a, b| b.area().abs().total_cmp(&a.area().abs()));
        let mut rims = rims.into_iter();
        let outer = rims.next().ok_or(Error::Empty)?;
        let b = Bounds::of(outer.pts.iter().map(|p| [p[0], p[1], 0.0]));
        let f = Frame { o: [-b.min[0], -b.min[1], 0.0], ..Frame::XY };
        let mut holes: Vec<Loop> = rims.filter(|l| outer.pts.len() > 2 && crate::make::inside(&outer.pts, l.pts[0])).collect();
        // Löcher, die den Rand oder einander berühren, lassen sich nicht als eigener Rand führen.
        let mut round: Vec<(V2, f64)> = vec![];
        for (c, d) in &self.drills {
            let r = d / 2.0;
            let rim = |l: &Loop| (0..l.pts.len()).map(|i| crate::sheet::seg_dist(l.pts[i], l.pts[(i + 1) % l.pts.len()], *c)).fold(f64::MAX, f64::min) < r + 0.01;
            let free = *d > 0.05 && crate::make::inside(&outer.pts, *c) && !rim(&outer) && !holes.iter().any(|h| rim(h) || crate::make::inside(&h.pts, *c)) && !round.iter().any(|o| dist2(o.0, *c) < o.1 + r + 0.01);
            if free {
                round.push((*c, r));
            }
        }
        holes.extend(round.iter().map(|(c, r)| Loop::circle(*c, *r, 0)));
        let mut n = outer.src.iter().map(|s| s.0 + 1).max().unwrap_or(1);
        for h in &mut holes {
            let own = h.src.iter().map(|s| s.0 + 1).max().unwrap_or(1);
            h.src.iter_mut().for_each(|s| s.0 += n);
            n += own;
        }
        let made = |name: &str, solid: Solid, color| Piece { name: name.into(), solid, color, mended: false };
        let mut out = vec![made(&self.name, prism(&Region::new(outer, holes), &f, [0.0, self.t], 0.0, 1)?, None)];
        let chips = self.chips.iter().filter(|c| c.z[1] - c.z[0] > 1e-3).filter_map(|c| {
            let z = if c.under { [-c.z[1], -c.z[0]] } else { c.z.map(|z| z + self.t) };
            Some((c, prism(&Region::new(c.shape.clone(), vec![]), &f, z, 0.0, 1).ok()?))
        });
        if self.chips.len() <= MOST {
            out.extend(chips.map(|(c, s)| made(&c.name, s, Some(c.color))));
            return Ok(out);
        }
        let mut sides: [Vec<Arc<Solid>>; 2] = Default::default();
        chips.for_each(|(c, s)| sides[usize::from(c.under)].push(Arc::new(s)));
        for (l, name) in sides.iter().zip(["Top", "Bottom"]).filter(|s| !s.0.is_empty()) {
            out.push(made(name, unite(l)?, Some(BLACK)));
        }
        Ok(out)
    }
}
const BLACK: [u8; 3] = [46, 48, 52];
const TAN: [u8; 3] = [196, 164, 116];
const METAL: [u8; 3] = [176, 180, 186];
/// Farbe nach dem Buchstaben, mit dem das Bauteil heißt.
fn tint(mark: &str) -> [u8; 3] {
    match kind(mark) {
        "C" => TAN,
        "Y" | "X" | "SW" | "S" | "ANT" => METAL,
        "D" | "LED" => [214, 70, 60],
        _ => BLACK,
    }
}
fn kind(mark: &str) -> &str {
    mark.trim_end_matches(|c: char| !c.is_ascii_alphabetic())
}

// IDF

/// Zerlegt eine Zeile; Angaben mit Leerzeichen stehen in Anführungszeichen.
fn words(l: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = l.trim();
    while !rest.is_empty() {
        let (w, r) = if let Some(q) = rest.strip_prefix('"') { q.split_once('"').unwrap_or((q, "")) } else { rest.split_once(char::is_whitespace).unwrap_or((rest, "")) };
        out.push(w.to_string());
        rest = r.trim_start();
    }
    out
}
/// Abschnitte einer Datei: Name und Zeilen.
fn sections(d: &[u8]) -> Vec<(String, Vec<Vec<String>>)> {
    let mut out: Vec<(String, Vec<Vec<String>>)> = vec![];
    let mut open = false;
    for l in String::from_utf8_lossy(d).lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        if let Some(n) = l.trim().strip_prefix('.') {
            open = !n.to_ascii_uppercase().starts_with("END_");
            if open {
                out.push((n.split_whitespace().next().unwrap_or("").to_ascii_uppercase(), vec![]));
            }
        } else if let Some(s) = out.last_mut().filter(|_| open) {
            s.1.push(words(l));
        }
    }
    out
}
fn val(w: Option<&String>) -> Result<f64, Error> {
    w.and_then(|w| w.parse::<f64>().ok()).filter(|v| v.is_finite()).ok_or(Error::Damaged)
}
/// Ränder aus Zeilen mit Nummer, x, y und Winkel zum vorigen Punkt.
fn rims(l: &[Vec<String>], k: f64) -> Result<Vec<Loop>, Error> {
    let mut by: Vec<(String, Vec<(V2, f64)>)> = vec![];
    for w in l {
        let p = ([val(w.get(1))? * k, val(w.get(2))? * k], val(w.get(3)).unwrap_or(0.0));
        match by.last_mut().filter(|b| b.0 == w[0]) {
            Some(b) => b.1.push(p),
            None => by.push((w[0].clone(), vec![p])),
        }
    }
    Ok(by
        .into_iter()
        .filter_map(|(_, p)| {
            // Ein voller Kreis nennt seine Mitte und einen Punkt darauf.
            if let [(c, _), (q, a)] = p[..] && a.abs() >= 360.0 {
                return (dist2(c, q) > 1e-6).then(|| Loop::circle(c, dist2(c, q), 0));
            }
            let run: Vec<Seg> = p.windows(2).map(|w| arc(w[0].0, w[1].0, w[1].1)).collect();
            let (a, b) = (p.first()?.0, p.last()?.0);
            ring(&if dist2(a, b) > 1e-6 { [run, vec![Seg::Line(b, a)]].concat() } else { run })
        })
        .collect())
}
/// Bogen von `a` nach `b` mit diesem Winkel in Grad.
fn arc(a: V2, b: V2, deg: f64) -> Seg {
    let w = deg.to_radians();
    if w.abs() < 1e-9 {
        return Seg::Line(a, b);
    }
    let d = sub2(b, a);
    let m = mul2(add2(a, b), 0.5);
    Seg::Arc(add2(m, mul2([-d[1], d[0]], 0.5 / (w / 2.0).tan())), a, w)
}
/// `parts` ist die zweite Datei mit den Formen der Bauteile.
pub fn idf(d: &[u8], parts: Option<&[u8]>) -> Result<Board, Error> {
    let s = sections(d);
    let unit = |s: &[Vec<String>], i: usize| s.get(i).is_some_and(|l| l.iter().any(|w| w.eq_ignore_ascii_case("THOU")));
    let find = |n: &str| s.iter().find(|x| x.0 == n).map(|x| &x.1[..]);
    let head = find("HEADER").ok_or(Error::Damaged)?;
    let k = if unit(head, 1) { 0.0254 } else { 1.0 };
    let out = find("BOARD_OUTLINE").or(find("PANEL_OUTLINE")).ok_or(Error::Damaged)?;
    let t = val(out.first().and_then(|l| l.first()))? * k;
    let mut b = Board { name: head.get(1).and_then(|l| l.first()).cloned().unwrap_or_default(), t, outline: rims(&out[1..], k)?, drills: vec![], chips: vec![] };
    for l in s.iter().filter(|x| x.0 == "DRILLED_HOLES").flat_map(|x| &x.1) {
        b.drills.push(([val(l.get(1))? * k, val(l.get(2))? * k], val(l.first())? * k));
    }
    // Formen nach Gehäuse und Teilenummer
    let mut lib: HashMap<(String, String), (Vec<Loop>, f64)> = HashMap::new();
    for (n, l) in parts.map(sections).unwrap_or_default() {
        if let (true, Some([g, p, u, h, ..])) = (n == "ELECTRICAL" || n == "MECHANICAL", l.first().map(|l| &l[..])) {
            let k = if u.eq_ignore_ascii_case("THOU") { 0.0254 } else { 1.0 };
            lib.insert((g.clone(), p.clone()), (rims(&l[1..], k)?, val(Some(h))? * k));
        }
    }
    for l in s.iter().filter(|x| x.0 == "PLACEMENT").flat_map(|x| x.1.as_chunks::<2>().0) {
        let [what, at] = l;
        let [g, p, mark] = &what[..] else { continue };
        let Some((shape, h)) = lib.get(&(g.clone(), p.clone())) else { continue };
        let Some(shape) = shape.iter().max_by(|a, b| a.area().abs().total_cmp(&b.area().abs())) else { continue };
        let under = at.get(4).is_some_and(|s| s.eq_ignore_ascii_case("BOTTOM"));
        let (o, lift, turn) = ([val(at.first())? * k, val(at.get(1))? * k], val(at.get(2))? * k, val(at.get(3))?.to_radians());
        let place = |q: V2| add2(o, turned([if under { -q[0] } else { q[0] }, q[1]], turn));
        let src = shape.src.iter().map(|s| (s.0, if let Trace::Arc { c, r } = s.1 { Trace::Arc { c: place(c), r } } else { s.1 })).collect();
        let shape = Loop { pts: shape.pts.iter().map(|q| place(*q)).collect(), src };
        let mark = if mark.eq_ignore_ascii_case("NOREFDES") || mark.eq_ignore_ascii_case("BOARD") { g } else { mark };
        b.chips.push(Chip { name: mark.clone(), color: tint(mark), shape, z: [lift, lift + h.max(0.0)], under });
    }
    Ok(b)
}

// KiCad

enum Tree {
    Word(String),
    List(Vec<Tree>),
}
impl Tree {
    fn list(&self) -> &[Tree] {
        if let Tree::List(l) = self { l } else { &[] }
    }
    fn word(&self) -> &str {
        if let Tree::Word(w) = self { w } else { "" }
    }
    fn name(&self) -> &str {
        self.list().first().map_or("", Tree::word)
    }
    fn all<'a>(&'a self, n: &'a str) -> impl Iterator<Item = &'a Tree> {
        self.list().iter().filter(move |t| t.name() == n)
    }
    fn get(&self, n: &str) -> Option<&Tree> {
        self.list().iter().find(|t| t.name() == n)
    }
    fn arg(&self, i: usize) -> &str {
        self.list().get(i).map_or("", Tree::word)
    }
    fn num(&self, i: usize) -> Option<f64> {
        self.arg(i).parse().ok().filter(|v: &f64| v.is_finite())
    }
    /// Punkt mit y nach oben; in der Datei zeigt y nach unten.
    fn point(&self, n: &str) -> Option<V2> {
        let t = self.get(n)?;
        Some([t.num(1)?, -t.num(2)?])
    }
    fn on(&self, layer: &str) -> bool {
        self.get("layer").is_some_and(|l| l.arg(1) == layer) || self.get("layers").is_some_and(|l| l.list().iter().any(|w| w.word() == layer))
    }
}
fn tree(s: &str) -> Result<Tree, Error> {
    let mut open: Vec<Vec<Tree>> = vec![];
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let word = match c {
            '(' => {
                open.push(vec![]);
                continue;
            }
            ')' => {
                let l = Tree::List(open.pop().ok_or(Error::Damaged)?);
                match open.last_mut() {
                    Some(o) => o.push(l),
                    None => return Ok(l),
                }
                continue;
            }
            '"' => {
                let mut w = String::new();
                loop {
                    match it.next().ok_or(Error::Damaged)?.1 {
                        '"' => break,
                        '\\' => w.push(it.next().ok_or(Error::Damaged)?.1),
                        c => w.push(c),
                    }
                }
                w
            }
            c if c.is_whitespace() => continue,
            _ => {
                let mut end = i + c.len_utf8();
                while let Some((j, c)) = it.next_if(|c| !c.1.is_whitespace() && !matches!(c.1, '(' | ')')) {
                    end = j + c.len_utf8();
                }
                s[i..end].to_string()
            }
        };
        open.last_mut().ok_or(Error::Damaged)?.push(Tree::Word(word));
    }
    Err(Error::Damaged)
}
/// Linien eines Zeichenelements. `what` ist sein Name ohne `gr_` oder `fp_`.
fn drawn(t: &Tree, what: &str) -> Option<Vec<Seg>> {
    let ring = |p: &[V2]| (0..p.len()).map(|i| Seg::Line(p[i], p[(i + 1) % p.len()])).collect();
    Some(match what {
        "line" => vec![Seg::Line(t.point("start")?, t.point("end")?)],
        "rect" => {
            let (a, b) = (t.point("start")?, t.point("end")?);
            ring(&[a, [b[0], a[1]], b, [a[0], b[1]]])
        }
        "circle" => vec![Seg::Arc(t.point("center")?, t.point("end")?, std::f64::consts::TAU)],
        "arc" => match t.point("mid") {
            Some(m) => vec![Seg::through(t.point("start")?, m, t.point("end")?)],
            // Ältere Dateien nennen Mitte, Anfang und Winkel im Uhrzeigersinn.
            None => vec![Seg::Arc(t.point("start")?, t.point("end")?, -t.get("angle")?.num(1)?.to_radians())],
        },
        "poly" => ring(&t.get("pts")?.all("xy").filter_map(|p| Some([p.num(1)?, -p.num(2)?])).collect::<Vec<_>>()),
        _ => return None,
    })
}
/// Übliche Höhe eines Gehäuses. Die Datei nennt keine, die 3D-Modelle liegen woanders.
fn tall(mark: &str, foot: &str, through: bool, small: f64) -> f64 {
    let has = |l: &[&str]| l.iter().any(|s| foot.contains(s));
    match kind(mark) {
        "R" | "RN" if !through => 0.55,
        "C" if !through && !has(&["elec", "Elec"]) => small.clamp(0.3, 2.5),
        "C" => 8.0,
        "D" | "LED" => if through { 5.0 } else { 1.1 },
        "L" | "FB" => if small > 3.0 { small * 0.6 } else { small.max(0.4) },
        "Q" if !through => 1.1,
        "J" | "P" | "CN" | "CON" => if has(&["USB"]) { 3.2 } else if through { 8.5 } else { 3.0 },
        "SW" | "S" => 4.0,
        "Y" | "X" => if through { 3.5 } else { 1.0 },
        "U" | "IC" => if through || has(&["DIP"]) { 4.0 } else if has(&["ESP32", "Module"]) { 3.2 } else if has(&["QFN", "DFN", "BGA", "SOT"]) { 1.0 } else { 1.6 },
        "K" => 15.0,
        "BT" => 5.0,
        _ if through => 3.0,
        _ => 1.0,
    }
}
pub fn kicad(d: &[u8]) -> Result<Board, Error> {
    let t = tree(&String::from_utf8_lossy(d))?;
    if t.name() != "kicad_pcb" {
        return Err(Error::Format);
    }
    let edge = "Edge.Cuts";
    let mut segs: Vec<Seg> = t.list().iter().filter(|g| g.on(edge)).filter_map(|g| drawn(g, g.name().strip_prefix("gr_")?)).flatten().collect();
    let thick = t.get("general").and_then(|g| g.get("thickness")?.num(1)).unwrap_or(1.6);
    let title = t.get("title_block").and_then(|b| b.get("title")).map_or("", |t| t.arg(1));
    let mut b = Board { name: title.into(), t: thick, outline: vec![], drills: vec![], chips: vec![] };
    for f in t.list().iter().filter(|f| matches!(f.name(), "footprint" | "module")) {
        let Some(at) = f.get("at").and_then(|a| Some(([a.num(1)?, -a.num(2)?], a.num(3).unwrap_or(0.0).to_radians()))) else { continue };
        let place = |q: V2| add2(at.0, turned(q, at.1));
        let mark = f.all("property").find(|p| p.arg(1) == "Reference").map(|p| p.arg(2)).or_else(|| f.all("fp_text").find(|p| p.arg(1) == "reference").map(|p| p.arg(2))).unwrap_or("");
        let under = f.on("B.Cu");
        let mut through = false;
        let mut pads = vec![];
        for p in f.all("pad") {
            let Some(q) = p.point("at") else { continue };
            let size = p.get("size").map_or([0.0; 2], |s| [s.num(1).unwrap_or(0.0), s.num(2).unwrap_or(0.0)]);
            pads.extend([sub2(q, mul2(size, 0.5)), add2(q, mul2(size, 0.5))]);
            let Some(h) = p.get("drill") else { continue };
            through |= p.arg(2) == "thru_hole";
            let q = place(q);
            if h.arg(1) == "oval" {
                let (Some(w), own) = (h.num(2), p.get("at").and_then(|a| a.num(3)).unwrap_or(0.0).to_radians()) else { continue };
                let l = h.num(3).unwrap_or(w);
                let (r, half) = (w.min(l) / 2.0, (w - l).abs() / 2.0);
                let u = turned(if w > l { [1.0, 0.0] } else { [0.0, 1.0] }, own);
                let (a, z, n) = (mad2(q, u, half), mad2(q, u, -half), mul2([-u[1], u[0]], r));
                let pi = std::f64::consts::PI;
                if r > 0.05 && half > 0.01 {
                    segs.extend([Seg::Line(sub2(z, n), sub2(a, n)), Seg::Arc(a, sub2(a, n), pi), Seg::Line(add2(a, n), add2(z, n)), Seg::Arc(z, add2(z, n), pi)]);
                }
            } else if let Some(d) = h.num(1) {
                b.drills.push((q, d));
            }
        }
        let shown = |layer: &str| -> Vec<Seg> { f.list().iter().filter(|g| g.on(layer)).filter_map(|g| drawn(g, g.name().strip_prefix("fp_")?)).flatten().collect() };
        segs.extend(shown(edge).into_iter().map(|s| match s {
            Seg::Line(p, q) => Seg::Line(place(p), place(q)),
            Seg::Arc(c, p, w) => Seg::Arc(place(c), place(p), w),
        }));
        // Bohrungen, Prüfpunkte und Aufdrucke haben keinen Körper.
        if mark.is_empty() || pads.is_empty() || matches!(kind(mark), "H" | "MH" | "TP" | "FID" | "REF" | "G" | "JP" | "NT" | "LOGO") {
            continue;
        }
        let side = if under { "B" } else { "F" };
        let box_of = |s: &[Seg]| Bounds::of(s.iter().flat_map(Seg::corners).map(|p| [p[0], p[1], 0.0]));
        let mut size = box_of(&shown(&format!("{side}.Fab")));
        if size.is_empty() {
            size = box_of(&shown(&format!("{side}.CrtYd")));
        }
        if size.is_empty() {
            size = Bounds::of(pads.iter().map(|p| [p[0], p[1], 0.0]));
        }
        let (lo, hi) = (size.min, size.max);
        let small = (hi[0] - lo[0]).min(hi[1] - lo[1]);
        if small < 0.05 {
            continue;
        }
        let shape = Loop::polygon([[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]].map(place).to_vec());
        b.chips.push(Chip { name: mark.into(), color: tint(mark), shape, z: [0.0, tall(mark, f.arg(1), through, small)], under });
    }
    b.outline = chained(segs);
    Ok(b)
}
fn mad2(a: V2, d: V2, k: f64) -> V2 {
    add2(a, mul2(d, k))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io;
    use crate::model::{Design, Model};
    use std::f64::consts::PI;

    const EMN: &str = ".HEADER\nBOARD_FILE 3.0 \"PixelFlop\" 2026/12/27 1\n\"Test Platine\" MM\n.END_HEADER\n.BOARD_OUTLINE ECAD\n1.6\n0 5 5 0\n0 55 5 0\n0 55 35 180\n0 5 35 0\n0 5 5 0\n1 20 20 0\n1 24 20 360\n.END_BOARD_OUTLINE\n.DRILLED_HOLES\n3.2 10 10 NPTH BOARD MTG ECAD\n3.2 5 20 NPTH BOARD MTG ECAD\n.END_DRILLED_HOLES\n.PLACEMENT\nSOIC8 LM358 U1\n40 20 0 90 TOP PLACED\nSOIC8 LM358 U2\n40 20 0.5 0 BOTTOM PLACED\nXX YY U3\n1 1 0 0 TOP PLACED\n.END_PLACEMENT\n";
    const EMP: &str = ".HEADER\nLIBRARY_FILE 3.0 x 2026/12/27 1\n.END_HEADER\n.ELECTRICAL\nSOIC8 LM358 THOU 60\n0 -100 -50 0\n0 100 -50 0\n0 100 50 0\n0 -100 50 0\n0 -100 -50 0\n.END_ELECTRICAL\n";
    #[test]
    fn an_idf_board_with_holes_and_chips() {
        let s = idf(EMN.as_bytes(), Some(EMP.as_bytes())).unwrap().solids().unwrap();
        assert_eq!(s.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Test Platine", "U1", "U2"]);
        // Halbkreis rechts, Ausschnitt mit 8 mm und eine Bohrung; die zweite Bohrung liegt auf dem Rand.
        let want = (50.0 * 30.0 + PI * 225.0 / 2.0 - PI * 16.0 - PI * 1.6 * 1.6) * 1.6;
        let b = s[0].solid.bounds();
        assert!((s[0].solid.mass().volume - want).abs() < 2.0, "{} statt {want}", s[0].solid.mass().volume);
        assert!((b.max[0] - 65.0).abs() < 0.02 && b.min == [0.0; 3], "{b:?}");
        let (u1, u2) = (s[1].solid.bounds(), s[2].solid.bounds());
        assert!((u1.size()[0] - 2.54).abs() < 1e-6 && (u1.max[2] - 1.6 - 1.524).abs() < 1e-6, "{u1:?}");
        assert!((u2.size()[0] - 5.08).abs() < 1e-6 && (u2.max[2] + 0.5).abs() < 1e-6, "{u2:?}");
        // Ohne zweite Datei bleibt die nackte Platte.
        let mut d = Design::new(Model::default());
        d.edit("", |m| io::import(m, EMN.as_bytes(), "emn").unwrap());
        assert_eq!(d.state().bodies.len(), 1);
        assert_eq!(d.model.look(d.state().bodies[0].id).unwrap().material, MATERIAL);
    }
    #[test]
    fn a_kicad_board() {
        let s = r#"(kicad_pcb (version 20240108) (generator "pcbnew") (general (thickness 1.2))
  (title_block (title "Lampe \"1\""))
  (gr_line (start 100 100) (end 140 100) (layer "Edge.Cuts"))
  (gr_arc (start 140 100) (mid 143.535534 101.464466) (end 145 105) (layer "Edge.Cuts"))
  (gr_line (start 145 130) (end 145 105) (layer "Edge.Cuts"))
  (gr_line (start 145 130) (end 100 130) (layer "Edge.Cuts"))
  (gr_line (start 100 130) (end 100 100) (layer "Edge.Cuts"))
  (gr_line (start 0 0) (end 5 5) (layer "F.SilkS"))
  (footprint "Resistor_SMD:R_0603" (layer "F.Cu") (at 110 110 90)
    (property "Reference" "R1" (at 0 0 0))
    (fp_rect (start -0.8 -0.4) (end 0.8 0.4) (layer "F.Fab"))
    (pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu")) (pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu")))
  (footprint "Connector:Pin" (layer "B.Cu") (at 130 120)
    (fp_text reference "J1" (at 0 0) (layer "B.SilkS"))
    (pad "1" thru_hole circle (at 0 0) (size 1.7 1.7) (drill 1)) (pad "2" thru_hole oval (at 0 2.54) (size 1.7 1.7) (drill oval 1 2)))
  (footprint "MountingHole" (layer "F.Cu") (at 105 125) (property "Reference" "H1") (pad "" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2))))"#;
        let s = kicad(s.as_bytes()).unwrap().solids().unwrap();
        assert_eq!(s.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Lampe \"1\"", "R1", "J1"]);
        let slot = PI / 4.0 + 1.0;
        let want = (45.0 * 30.0 - 25.0 * (1.0 - PI / 4.0) - PI / 4.0 - slot - PI * 2.56) * 1.2;
        assert!((s[0].solid.mass().volume - want).abs() < 0.3, "{} statt {want}", s[0].solid.mass().volume);
        let (r, j) = (s[1].solid.bounds(), s[2].solid.bounds());
        assert!((r.size()[1] - 1.6).abs() < 1e-6 && (r.center()[0] - 10.0).abs() < 1e-6 && (r.center()[1] - 20.0).abs() < 1e-6 && r.min[2] == 1.2, "{r:?}");
        assert!(j.max[2] == 0.0 && j.min[2] < -5.0 && (j.center()[1] - 8.73).abs() < 1e-6, "{j:?}");
        assert_eq!(kicad(b"(kicad_sch)").err(), Some(Error::Format));
        assert_eq!(kicad(b"(kicad_pcb (general").err(), Some(Error::Damaged));
    }
}
