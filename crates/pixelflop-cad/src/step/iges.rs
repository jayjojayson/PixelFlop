//! Liest IGES-Dateien: Volumen mit Hülle ebenso wie lose, beschnittene Flächen, die zu Körpern zusammengesetzt werden.

use super::build::Build;
use super::curve::Curve;
use super::read::Piece;
use super::skin::Skin;
use crate::Error;
use crate::math::*;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Eintrag im Verzeichnis samt seinen Werten; Texte stehen für sich.
struct Item {
    kind: i64,
    form: i64,
    map: i64,
    color: i64,
    status: String,
    label: String,
    v: Vec<Arg>,
}
enum Arg {
    Num(f64),
    Text(String),
}
impl Item {
    fn num(&self, i: usize) -> f64 {
        match self.v.get(i) {
            Some(Arg::Num(v)) => *v,
            _ => 0.0,
        }
    }
    fn id(&self, i: usize) -> i64 {
        self.num(i) as i64
    }
    /// Zahl von Einträgen, die nicht größer sein kann als der Datensatz.
    fn count(&self, i: usize) -> usize {
        (self.num(i).max(0.0) as usize).min(self.v.len())
    }
    fn v3(&self, i: usize) -> V3 {
        [self.num(i), self.num(i + 1), self.num(i + 2)]
    }
    fn ids(&self, from: usize, n: usize, step: usize) -> Vec<i64> {
        (0..n).map(|k| self.id(from + k * step)).collect()
    }
    fn hidden(&self) -> bool {
        self.status.starts_with("01")
    }
    /// Hängt der Eintrag an einem anderen?
    fn part(&self) -> bool {
        self.status.as_bytes().get(3).is_some_and(|c| matches!(c, b'1' | b'3'))
    }
}
/// Zerlegt Werte; Trennzeichen legt der Kopf der Datei fest.
fn args(s: &str, sep: char, end: char) -> Vec<Arg> {
    let c: Vec<char> = s.chars().collect();
    let (mut i, mut out) = (0, vec![]);
    while i < c.len() {
        while c.get(i) == Some(&' ') {
            i += 1;
        }
        let from = i;
        while c.get(i).is_some_and(char::is_ascii_digit) {
            i += 1;
        }
        if i > from && c.get(i) == Some(&'H') {
            let n: usize = c[from..i].iter().collect::<String>().parse().unwrap_or(0);
            let to = (i + 1).saturating_add(n).min(c.len());
            out.push(Arg::Text(c[i + 1..to].iter().collect::<String>().trim().into()));
            i = to;
        } else {
            i = from;
            while i < c.len() && c[i] != sep && c[i] != end {
                i += 1;
            }
            let t: String = c[from..i].iter().filter(|c| **c != ' ').map(|c| if matches!(c, 'D' | 'd') { 'E' } else { *c }).collect();
            out.push(Arg::Num(t.parse().ok().filter(|v: &f64| v.is_finite()).unwrap_or(0.0)));
        }
        while i < c.len() && c[i] != sep && c[i] != end {
            i += 1;
        }
        if c.get(i) == Some(&end) || i >= c.len() {
            break;
        }
        i += 1;
    }
    out
}

struct File {
    e: BTreeMap<i64, Item>,
    /// Länge einer Einheit in Millimetern und kleinster Abstand.
    unit: f64,
    fine: f64,
}
fn parse(d: &[u8]) -> Option<File> {
    let text: String = d.iter().map(|b| *b as char).collect();
    let (mut g, mut dir, mut par) = (String::new(), vec![], BTreeMap::new());
    for l in text.lines().map(|l| l.trim_end_matches('\r')).filter(|l| l.is_ascii() && l.len() >= 73 || l.chars().count() >= 73) {
        let c: Vec<char> = l.chars().collect();
        let body = |n: usize| c[..n].iter().collect::<String>();
        let nr = c[73..].iter().collect::<String>().trim().parse::<i64>().ok();
        match c[72] {
            'G' => g += &body(72),
            'D' => dir.push(body(72)),
            'P' => _ = par.insert(nr?, body(64)),
            _ => {}
        }
    }
    // Vorn stehen die Trennzeichen selbst, oder nichts für Komma und Semikolon.
    let c: Vec<char> = g.chars().collect();
    let (sep, rest) = if c.first() == Some(&'1') && c.get(1) == Some(&'H') { (*c.get(2)?, 4) } else { (',', 1) };
    let end = if c.get(rest) == Some(&'1') && c.get(rest + 1) == Some(&'H') { *c.get(rest + 2)? } else { ';' };
    // Das Endzeichen steht als Text im Kopf und darf ihn nicht beenden.
    let g = args(&g, sep, end);
    let num = |i: usize| if let Some(Arg::Num(v)) = g.get(i) { *v } else { 0.0 };
    let unit = match (num(13) as i64, g.get(14)) {
        (3, Some(Arg::Text(n))) => match n.to_ascii_uppercase().as_str() {
            "IN" | "INCH" => 25.4,
            "FT" => 304.8,
            "M" => 1000.0,
            "CM" => 10.0,
            "MIL" => 0.0254,
            "UM" => 0.001,
            _ => 1.0,
        },
        (1, _) => 25.4,
        (4, _) => 304.8,
        (5, _) => 1_609_344.0,
        (6, _) => 1000.0,
        (7, _) => 1e6,
        (8, _) => 0.0254,
        (9, _) => 0.001,
        (10, _) => 10.0,
        (11, _) => 0.000_025_4,
        _ => 1.0,
    };
    let scale = if num(12) > 0.0 { num(12) } else { 1.0 };
    let mut e = BTreeMap::new();
    for (i, d) in dir.chunks_exact(2).enumerate() {
        let f = |l: usize, k: usize| d[l].chars().skip(k * 8).take(8).collect::<String>().trim().to_string();
        let n = |l: usize, k: usize| f(l, k).parse::<i64>().unwrap_or(0);
        let (at, lines) = (n(0, 1), n(1, 3).clamp(1, 1_000_000));
        let s: String = par.range(at..at + lines).map(|l| l.1.as_str()).collect();
        let status: String = d[0].chars().skip(64).take(8).map(|c| if c == ' ' { '0' } else { c }).collect();
        e.insert(2 * i as i64 + 1, Item { kind: n(0, 0), form: n(1, 4), map: n(0, 6), color: n(1, 2), status, label: f(1, 7), v: args(&s, sep, end) });
    }
    (!e.is_empty()).then_some(File { e, unit: unit / scale, fine: num(18).max(0.0) })
}

/// Kurvenstück mit Anfang und Ende in Richtung der Kurve; `way` sagt, ob es so herum durchlaufen wird.
#[derive(Clone)]
struct Bit {
    c: Curve,
    ends: [V3; 2],
    way: bool,
}
impl Bit {
    fn new(c: Curve, t: [f64; 2]) -> Bit {
        let ends = t.map(|t| c.at(t));
        Bit { c, ends, way: true }
    }
    fn mapped(&self, m: &Map) -> Bit {
        Bit { c: self.c.mapped(m), ends: self.ends.map(|p| m.at(p)), way: self.way }
    }
    /// Bereich des Parameters, in dem das Stück liegt.
    fn span(&self) -> [f64; 2] {
        let (r, w) = self.c.range();
        let (a, b) = (self.c.find(self.ends[0]), self.c.find(self.ends[1]));
        match w {
            Some(w) if b <= a + 1e-9 * w => [a, b + w],
            None if (a - b).abs() < 1e-12 => r,
            _ => [a, b],
        }
    }
    fn at(&self, t: f64) -> V3 {
        let [a, b] = self.span();
        let mut x = if self.way { a + (b - a) * t } else { b + (a - b) * t };
        if let ([lo, hi], Some(_)) = self.c.range() {
            if x > hi {
                x -= hi - lo;
            }
        }
        self.c.at(x)
    }
}
/// Streckenzug als Spline ersten Grades.
fn chain(p: Vec<V3>) -> Curve {
    let mut k: Vec<f64> = (0..p.len()).map(|i| i as f64).collect();
    k.insert(0, 0.0);
    k.push((p.len() - 1) as f64);
    Curve::Spline { deg: 1, w: vec![1.0; p.len()], k, p }
}
/// Bézier-Stücke dritten Grades hintereinander; benachbarte teilen sich einen Punkt.
fn joints(t: &[f64], deg: usize) -> Vec<f64> {
    let mut k = vec![t[0]];
    t.iter().for_each(|t| k.extend(std::iter::repeat_n(*t, deg)));
    k.push(t[t.len() - 1]);
    k
}
/// Punkte eines Bézier-Stücks zu einem Polynom dritten Grades über eine Länge.
fn cubic(c: [V3; 4], h: f64) -> [V3; 4] {
    let (b, d, e) = (mul(c[1], h), mul(c[2], h * h), mul(c[3], h * h * h));
    let p1 = mad(c[0], b, 1.0 / 3.0);
    let p2 = add(mad(c[0], b, 2.0 / 3.0), mul(d, 1.0 / 3.0));
    [c[0], p1, p2, add(add(c[0], b), add(d, e))]
}

/// Trägerfläche mit Bereich beider Parameter, wie die Datei sie zählt.
struct Base {
    skin: Skin,
    turned: bool,
    /// Rechnet Parameter der Datei in die der Fläche um.
    uv: fn(&[f64; 4], V2) -> V2,
    r: [f64; 4],
    /// Ränder der ganzen Fläche, wenn sie begrenzt ist.
    rim: Vec<Vec<Bit>>,
}
struct Make<'a> {
    f: &'a File,
    b: Build,
    edges: HashMap<(i64, usize), u32>,
    dots: HashMap<(i64, usize), u32>,
}
impl File {
    fn get(&self, i: i64, kind: &[i64]) -> Option<&Item> {
        self.e.get(&i.abs()).filter(|e| kind.contains(&e.kind))
    }
    fn map(&self, i: i64, deep: usize) -> Map {
        let Some(e) = self.get(i, &[124]).filter(|_| i != 0 && deep < 8) else { return Map::ONE };
        let c = [0, 1, 2].map(|j| [e.num(1 + j), e.num(5 + j), e.num(9 + j)]);
        Map { c, t: [e.num(4), e.num(8), e.num(12)] }.then(&self.map(e.map, deep + 1))
    }
    /// Kurve als Folge von Stücken.
    fn curve(&self, i: i64, deep: usize) -> Option<Vec<Bit>> {
        let e = self.e.get(&i.abs()).filter(|_| i != 0 && deep < 12)?;
        let l = match e.kind {
            100 => {
                let z = e.num(1);
                let [c, a, b] = [2, 4, 6].map(|k| [e.num(k), e.num(k + 1), z]);
                let r = dist(c, a);
                let k = Curve::Round { c, x: [r, 0.0, 0.0], y: [0.0, r, 0.0] };
                vec![Bit { c: k, ends: if dist(a, b) < 1e-9 * r { [a, a] } else { [a, b] }, way: true }]
            }
            102 => {
                let mut l = vec![];
                for k in e.ids(2, e.count(1), 1) {
                    l.extend(self.curve(k, deep + 1)?);
                }
                l
            }
            104 => vec![conic(e)?],
            106 => {
                let n = e.count(2);
                let p: Vec<V3> = match e.id(1) {
                    1 => (0..n).map(|k| [e.num(4 + 2 * k), e.num(5 + 2 * k), e.num(3)]).collect(),
                    2 => (0..n).map(|k| e.v3(3 + 3 * k)).collect(),
                    3 => (0..n).map(|k| e.v3(3 + 6 * k)).collect(),
                    _ => return None,
                };
                if !matches!(e.form, 1..=3 | 11..=13 | 63) || p.len() < 2 {
                    return None;
                }
                p.windows(2).filter(|w| dist(w[0], w[1]) > 0.0).map(|w| Bit::new(Curve::Line { o: w[0], d: sub(w[1], w[0]) }, [0.0, 1.0])).collect()
            }
            110 => {
                let (a, b) = (e.v3(1), e.v3(4));
                if a == b {
                    return Some(vec![]);
                }
                vec![Bit { c: Curve::Line { o: a, d: sub(b, a) }, ends: [a, b], way: true }]
            }
            112 => {
                let n = e.count(4);
                let t: Vec<f64> = (0..=n).map(|k| e.num(5 + k)).collect();
                let mut p: Vec<V3> = vec![];
                for s in 0..n {
                    let q = |k: usize| e.num(6 + n + 12 * s + k);
                    let b = cubic([0, 1, 2, 3].map(|k| [q(k), q(4 + k), q(8 + k)]), t[s + 1] - t[s]);
                    p.extend(&b[usize::from(s > 0)..]);
                }
                if n == 0 || !t.is_sorted() || t[n] <= t[0] {
                    return None;
                }
                let k = joints(&t, 3);
                let r = [t[0], t[n]];
                vec![Bit::new(Curve::Spline { deg: 3, k, w: vec![1.0; p.len()], p }, r)]
            }
            126 => {
                let (n, deg) = (e.count(1), e.count(2));
                let k: Vec<f64> = (0..n + deg + 2).map(|k| e.num(7 + k)).collect();
                let at = 7 + k.len();
                let w: Vec<f64> = (0..=n).map(|k| e.num(at + k)).collect();
                let p: Vec<V3> = (0..=n).map(|k| e.v3(at + n + 1 + 3 * k)).collect();
                if deg == 0 || n < deg || !k.is_sorted() || k[n + 1] <= k[deg] || w.iter().any(|w| *w <= 0.0) {
                    return None;
                }
                let r = [0, 1].map(|j| e.num(at + 4 * (n + 1) + j));
                let whole = [k[deg], k[n + 1]];
                let r = if r[1] > r[0] { r.map(|t| t.clamp(whole[0], whole[1])) } else { whole };
                // Gerade Kurven bleiben gerade.
                let c = if p.len() == 2 { Curve::Line { o: p[0], d: sub(p[1], p[0]) } } else { Curve::Spline { deg, k, p, w } };
                if let Curve::Line { o, d } = c {
                    if len(d) == 0.0 {
                        return Some(vec![]);
                    }
                    let s = Curve::Line { o, d };
                    let h = r.map(|t| (t - whole[0]) / (whole[1] - whole[0]));
                    return Some(vec![Bit::new(s, h).mapped(&self.map(e.map, 0))]);
                }
                vec![Bit::new(c, r)]
            }
            _ => return None,
        };
        if e.map == 0 {
            return Some(l);
        }
        let m = self.map(e.map, 0);
        Some(l.iter().map(|b| b.mapped(&m)).collect())
    }
    /// Kurve aus einem Stück, notfalls als Streckenzug.
    fn single(&self, i: i64) -> Option<Bit> {
        let mut l = self.curve(i, 0)?;
        if l.len() == 1 {
            return l.pop();
        }
        let mut p: Vec<V3> = vec![];
        for b in &l {
            let n = if let Curve::Line { .. } = b.c { 1 } else { 24 };
            p.extend((usize::from(!p.is_empty())..=n).map(|k| b.at(k as f64 / n as f64)));
        }
        let end = [0.0, p.len().checked_sub(2)? as f64 + 1.0];
        Some(Bit::new(chain(p), end))
    }
    fn skin(&self, i: i64) -> Option<Base> {
        let e = self.e.get(&i.abs()).filter(|_| i != 0)?;
        let as_is: fn(&[f64; 4], V2) -> V2 = |_, p| p;
        let bare = |skin: Skin| Base { skin, turned: false, uv: |_, _| [f64::NAN; 2], r: [0.0; 4], rim: vec![] };
        let at = |i: i64| self.get(i, &[116]).map(|p| self.map(p.map, 0).at(p.v3(1)));
        let dir = |i: i64| self.get(i, &[123]).map(|p| p.v3(1));
        let round = |o: V3, z: V3, x: i64| {
            let f = Frame::on(o, z);
            dir(x).map_or(f, |x| {
                let x = sub(x, mul(unit(z), dot(x, unit(z))));
                if len(x) > 1e-9 { Frame { o, x: unit(x), y: cross(unit(z), unit(x)) } } else { f }
            })
        };
        let mut b = match e.kind {
            108 => {
                let n = e.v3(1);
                if len(n) == 0.0 {
                    return None;
                }
                bare(Skin::Plane(Frame::on(mul(n, e.num(4) / dot(n, n)), n)))
            }
            114 => {
                let (m, n) = (e.count(3), e.count(4));
                let t = [(0..=m).map(|k| e.num(5 + k)).collect::<Vec<_>>(), (0..=n).map(|k| e.num(6 + m + k)).collect::<Vec<_>>()];
                if m == 0 || n == 0 || t.iter().any(|t| !t.is_sorted()) || m.checked_mul(n)? > e.v.len() {
                    return None;
                }
                let size = [3 * m + 1, 3 * n + 1];
                let mut p = vec![[0.0; 3]; size[0] * size[1]];
                for i in 0..m {
                    for j in 0..n {
                        let q = 7 + m + n + 48 * (i * (n + 1) + j);
                        // Erst in der einen, dann in der anderen Richtung umrechnen.
                        let rows = [0, 1, 2, 3].map(|v| cubic([0, 1, 2, 3].map(|u| [0, 16, 32].map(|a| e.num(q + a + 4 * v + u))), t[0][i + 1] - t[0][i]));
                        for u in 0..4 {
                            let c = cubic([0, 1, 2, 3].map(|v| rows[v][u]), t[1][j + 1] - t[1][j]);
                            c.iter().enumerate().for_each(|(v, c)| p[(3 * i + u) * size[1] + 3 * j + v] = *c);
                        }
                    }
                }
                let k = [joints(&t[0], 3), joints(&t[1], 3)];
                let w = vec![1.0; p.len()];
                Base { uv: as_is, ..net([3, 3], k, size, p, w)? }
            }
            118 => {
                let (a, mut b) = (self.single(e.id(1))?, self.single(e.id(2))?);
                if e.id(3) == 1 {
                    b.way = !b.way;
                }
                let line = |b: &Bit| matches!(b.c, Curve::Line { .. });
                // Gerade gegen gerade ist genau, alles andere wird eng abgetastet.
                let n = if line(&a) && line(&b) { 1 } else { 96 };
                let p: Vec<V3> = (0..=n).flat_map(|k| [a.at(k as f64 / n as f64), b.at(k as f64 / n as f64)]).collect();
                let k: Vec<f64> = (0..=n).map(|k| k as f64 / n as f64).collect();
                let w = vec![1.0; p.len()];
                let mut s = Base { uv: as_is, ..net([1, 1], [joints(&k, 1), vec![0.0, 0.0, 1.0, 1.0]], [n + 1, 2], p, w)? };
                // An den Rändern zählen die echten Kurven, damit Nachbarn anschließen.
                let l = &mut s.rim[0];
                (l[0], l[2]) = (a, b);
                l[2].way = !l[2].way;
                s
            }
            120 => {
                let (x, g) = (self.single(e.id(1))?, self.single(e.id(2))?);
                let (o, z) = (x.ends[0], sub(x.ends[1], x.ends[0]));
                let f = Frame::on(o, z);
                let r = [g.span(), [e.num(3), e.num(4)]].concat();
                let r: [f64; 4] = [r[0], r[1], r[2], if r[3] > r[2] { r[3] } else { r[3] + TAU }];
                let turn = |a: f64| Map::turn(o, z, a);
                let mut rim = vec![];
                if r[3] - r[2] > TAU - 1e-6 {
                    let s = g.mapped(&turn(r[2]));
                    let ring = |p: V3, way: bool| {
                        let q = f.to2(p);
                        let c = f.up([0.0; 2], f.height(p));
                        Bit { c: Curve::Round { c, x: sub(p, c), y: cross(f.n(), sub(p, c)) }, ends: [p, p], way }.keep(len2(q))
                    };
                    let (a, b) = (g.ends[0], g.ends[1]);
                    rim.push([Some(s.clone()), ring(turn(r[2]).at(b), true), Some(Bit { way: !s.way, ..s.clone() }), ring(turn(r[2]).at(a), false)].into_iter().flatten().collect());
                } else {
                    let arc = |p: V3, way: bool| {
                        let q = f.to2(p);
                        let c = f.up([0.0; 2], f.height(p));
                        Bit { c: Curve::Round { c, x: sub(p, c), y: cross(f.n(), sub(p, c)) }, ends: [turn(r[2]).at(p), turn(r[3]).at(p)], way }.keep(len2(q))
                    };
                    let back = g.mapped(&turn(r[3]));
                    rim.push([Some(g.mapped(&turn(r[2]))), arc(g.ends[1], true), Some(Bit { way: !back.way, ..back }), arc(g.ends[0], false)].into_iter().flatten().collect());
                }
                Base { skin: Skin::Spin(g.c, f), turned: true, uv: |_, p| [p[1], p[0]], r, rim }
            }
            122 => {
                let g = self.single(e.id(1))?;
                let d = sub(e.v3(2), g.at(0.0));
                let s = g.span();
                let up = g.mapped(&Map::shift(d));
                let side = |p: V3, way: bool| Bit { c: Curve::Line { o: p, d }, ends: [p, add(p, d)], way };
                let rim = vec![vec![g.clone(), side(g.ends[1], true), Bit { way: !up.way, ..up }, side(g.ends[0], false)]];
                Base { skin: Skin::Pull(g.c, d), turned: false, uv: |r, p| [r[0] + (r[1] - r[0]) * p[0], p[1]], r: [s[0], s[1], 0.0, 1.0], rim }
            }
            128 => {
                let (n, deg) = ([e.count(1), e.count(2)], [e.count(3), e.count(4)]);
                let mut at = 10;
                let k = [0, 1].map(|d| {
                    let l: Vec<f64> = (0..n[d] + deg[d] + 2).map(|k| e.num(at + k)).collect();
                    at += l.len();
                    l
                });
                let n = n.map(|n| n + 1);
                let all = n[0].checked_mul(n[1]).filter(|a| at + 4 * a <= e.v.len())?;
                // In der Datei läuft die erste Richtung am schnellsten.
                let from = |i: usize| (i % n[1]) * n[0] + i / n[1];
                let w: Vec<f64> = (0..all).map(|i| e.num(at + from(i))).collect();
                let p: Vec<V3> = (0..all).map(|i| e.v3(at + all + 3 * from(i))).collect();
                Base { uv: as_is, ..net(deg, k, n, p, w)? }
            }
            190 => bare(Skin::Plane(round(at(e.id(1))?, dir(e.id(2))?, e.id(3)))),
            192 => bare(Skin::Cylinder(round(at(e.id(1))?, dir(e.id(2))?, e.id(4)), e.num(3))),
            194 => {
                let (o, z, k) = (at(e.id(1))?, unit(dir(e.id(2))?), e.num(4).to_radians().tan());
                if k <= 0.0 {
                    return None;
                }
                bare(Skin::Cone(round(mad(o, z, -e.num(3) / k), z, e.id(5)), k))
            }
            196 => bare(Skin::Sphere(round(at(e.id(1))?, dir(e.id(3)).unwrap_or([0.0, 0.0, 1.0]), e.id(4)), e.num(2))),
            198 => bare(Skin::Torus(round(at(e.id(1))?, dir(e.id(2))?, e.id(5)), e.num(3), e.num(4))),
            _ => return None,
        };
        if e.map != 0 {
            let m = self.map(e.map, 0);
            b.turned ^= b.skin.keeps(&m);
            b.skin = b.skin.mapped(&m)?;
            b.rim.iter_mut().flatten().for_each(|b| *b = b.mapped(&m));
        }
        Some(b)
    }
}
impl Bit {
    /// Kreise ohne Radius liegen auf der Achse und fallen weg.
    fn keep(self, r: f64) -> Option<Bit> {
        (r > 1e-9).then_some(self)
    }
}
/// Netz mit seinen vier Rändern.
fn net(deg: [usize; 2], k: [Vec<f64>; 2], n: [usize; 2], p: Vec<V3>, w: Vec<f64>) -> Option<Base> {
    let skin = Skin::checked(deg, k.clone(), n, p.clone(), w.clone())?;
    let r = [k[0][deg[0]], k[0][n[0]], k[1][deg[1]], k[1][n[1]]];
    let side = |d: usize, end: bool, way: bool| -> Option<Bit> {
        // `d` ist die Richtung, die am Rand entlangläuft.
        let o = 1 - d;
        let at = |i: usize| if d == 0 { i * n[1] + if end { n[1] - 1 } else { 0 } } else { i + if end { (n[0] - 1) * n[1] } else { 0 } };
        let ends = [k[o][0] == k[o][deg[o]], k[o][n[o]] == k[o][n[o] + deg[o]]];
        let c = if ends[usize::from(end)] {
            let p: Vec<V3> = (0..n[d]).map(|i| p[at(i)]).collect();
            if p.len() == 2 { Curve::Line { o: p[0], d: sub(p[1], p[0]) } } else { Curve::Spline { deg: deg[d], k: k[d].clone(), w: (0..n[d]).map(|i| w[at(i)]).collect(), p } }
        } else {
            let t = r[2 * o + usize::from(end)];
            let s = |i: usize| r[2 * d] + (r[2 * d + 1] - r[2 * d]) * i as f64 / 96.0;
            chain((0..=96).map(|i| if d == 0 { skin.at(s(i), t) } else { skin.at(t, s(i)) }).collect())
        };
        let t = if let Curve::Line { .. } = c { [0.0, 1.0] } else { c.range().0 };
        let (a, b) = (c.at(t[0]), c.at(t[1]));
        // Ein Rand, der auf einen Punkt schrumpft, ist keiner.
        let size = [0.25, 0.5, 0.75, 1.0].iter().map(|h| dist(c.at(t[0] + (t[1] - t[0]) * h), a)).fold(0.0, f64::max);
        (size > 1e-9).then_some(Bit { c, ends: [a, b], way })
    };
    let rim = vec![[side(0, false, true), side(1, true, true), side(0, true, false), side(1, false, false)].into_iter().flatten().collect()];
    Some(Base { skin, turned: false, uv: |_, p| p, r, rim })
}
fn conic(e: &Item) -> Option<Bit> {
    let [a, b, c, d, f, g] = [1, 2, 3, 4, 5, 6].map(|k| e.num(k));
    let z = e.num(7);
    let (p, q) = ([e.num(8), e.num(9)], [e.num(10), e.num(11)]);
    let det = 4.0 * a * c - b * b;
    let value = |p: V2| a * p[0] * p[0] + b * p[0] * p[1] + c * p[1] * p[1] + d * p[0] + f * p[1] + g;
    if det > 0.0 {
        // Ellipse: Mitte, Drehung und Halbachsen
        let m = [(b * f - 2.0 * c * d) / det, (b * d - 2.0 * a * f) / det];
        let w = 0.5 * b.atan2(a - c);
        let (s, t) = w.sin_cos();
        let x = a * t * t + b * s * t + c * s * s;
        let y = a * s * s - b * s * t + c * t * t;
        let h = -value(m);
        let (x, y) = ((h / x).sqrt(), (h / y).sqrt());
        if !(x.is_finite() && y.is_finite() && x > 0.0 && y > 0.0) {
            return None;
        }
        let k = Curve::Round { c: [m[0], m[1], z], x: [x * t, x * s, 0.0], y: [-y * s, y * t, 0.0] };
        return Some(Bit { c: k, ends: [[p[0], p[1], z], [q[0], q[1], z]], way: true });
    }
    // Parabel und Hyperbel sind je ein rationales Stück zweiten Grades: Schnitt der Tangenten und Punkt darüber.
    let grad = |p: V2| [2.0 * a * p[0] + b * p[1] + d, b * p[0] + 2.0 * c * p[1] + f];
    let (u, v) = (grad(p), grad(q));
    let n = u[0] * v[1] - u[1] * v[0];
    let (r, s) = (u[0] * p[0] + u[1] * p[1], v[0] * q[0] + v[1] * q[1]);
    let o = [(r * v[1] - s * u[1]) / n, (u[0] * s - v[0] * r) / n];
    let m = lerp2(p, q, 0.5);
    let (mut lo, mut hi) = (0.0, 1.0);
    let sign = value(m) > 0.0;
    if !o.iter().all(|v| v.is_finite()) || (value(o) > 0.0) == sign {
        return None;
    }
    for _ in 0..80 {
        let t = 0.5 * (lo + hi);
        if (value(lerp2(m, o, t)) > 0.0) == sign { lo = t } else { hi = t }
    }
    let w = lo / (1.0 - lo);
    let c = Curve::Spline { deg: 2, k: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], p: [p, o, q].map(|p| [p[0], p[1], z]).to_vec(), w: vec![1.0, w, 1.0] };
    (w > 0.0).then(|| Bit::new(c, [0.0, 1.0]))
}

impl Make<'_> {
    /// Rand aus einer Kurve auf der Fläche.
    fn rim(&self, i: i64, s: &Base) -> Option<Vec<Bit>> {
        let Some(e) = self.f.get(i, &[142]) else { return self.f.curve(i, 0) };
        if let Some(l) = self.f.curve(e.id(4), 0).filter(|l| !l.is_empty()) {
            return Some(l);
        }
        let l = self.f.curve(e.id(3), 0)?;
        self.lift(&l, s)
    }
    /// Hebt Kurven aus der Parameterebene auf die Fläche.
    fn lift(&self, l: &[Bit], s: &Base) -> Option<Vec<Bit>> {
        const N: usize = 48;
        l.iter()
            .map(|b| {
                let p: Vec<V3> = (0..=N).map(|k| { let q = b.at(k as f64 / N as f64); let u = (s.uv)(&s.r, [q[0], q[1]]); s.skin.at(u[0], u[1]) }).collect();
                p.iter().flatten().all(|v| v.is_finite()).then(|| Bit::new(chain(p), [0.0, N as f64]))
            })
            .collect()
    }
    fn face(&mut self, skin: Option<Base>, rims: Vec<Vec<Bit>>) -> u32 {
        let mut loops = vec![];
        for l in rims {
            let l: Vec<(u32, bool)> = l.into_iter().filter_map(|b| { let (e, same) = self.b.shared(b.c, b.ends[0], b.ends[1])?; Some((e, same == b.way)) }).collect();
            if !l.is_empty() {
                loops.push(l);
            }
        }
        let mut turned = skin.as_ref().is_some_and(|s| s.turned);
        let skin = skin.map(|s| s.skin.simple(&mut turned));
        self.b.face(skin, loops, !turned)
    }
    /// Beschnittene, begrenzte oder ganze Fläche.
    fn patch(&mut self, i: i64) -> Option<u32> {
        let e = self.f.e.get(&i)?;
        let on = |k: usize| self.f.skin(e.id(k));
        let (s, rims) = match e.kind {
            144 => {
                let s = on(1)?;
                let mut l = if e.id(2) == 0 { s.rim.clone() } else { vec![self.rim(e.id(4), &s)?] };
                for k in e.ids(5, e.count(3), 1) {
                    l.push(self.rim(k, &s)?);
                }
                (s, l)
            }
            143 => {
                let s = on(2)?;
                let mut l = vec![];
                for k in e.ids(4, e.count(3), 1) {
                    let Some(b) = self.f.get(k, &[141]) else { l.push(self.rim(k, &s)?); continue };
                    let (mut at, mut r) = (5, vec![]);
                    for _ in 0..b.count(4) {
                        let mut c = self.f.curve(b.id(at), 0)?;
                        if b.id(at + 1) == 2 {
                            c.reverse();
                            c.iter_mut().for_each(|c| c.way = !c.way);
                        }
                        r.extend(c);
                        at += 3 + b.count(at + 2);
                    }
                    l.push(r);
                }
                (s, l)
            }
            _ => {
                let s = self.f.skin(i)?;
                let l = s.rim.clone();
                if l.is_empty() {
                    return None;
                }
                (s, l)
            }
        };
        // Beschnittene Flächen dürfen selbst noch verschoben sein.
        if e.map != 0 && matches!(e.kind, 143 | 144) {
            let m = self.f.map(e.map, 0);
            let turned = s.turned ^ s.skin.keeps(&m);
            let s = Base { skin: s.skin.mapped(&m)?, turned, ..s };
            return Some(self.face(Some(s), rims.iter().map(|l| l.iter().map(|b| b.mapped(&m)).collect()).collect()));
        }
        Some(self.face(Some(s), rims))
    }
    fn dot(&mut self, l: i64, n: usize) -> Option<u32> {
        let e = self.f.get(l, &[502]).filter(|e| n >= 1 && n <= e.count(1))?;
        let b = &mut self.b;
        Some(*self.dots.entry((l, n)).or_insert_with(|| b.corner(e.v3(2 + 3 * (n - 1)))))
    }
    /// Flächen einer Hülle.
    fn shell(&mut self, i: i64, flip: bool) -> Vec<(u32, bool)> {
        let Some(e) = self.f.get(i, &[514]) else { return vec![] };
        let mut out = vec![];
        for k in 0..e.count(1) {
            let Some(f) = self.f.get(e.id(2 + 2 * k), &[510]) else { continue };
            let mut loops = vec![];
            for l in f.ids(4, f.count(2), 1) {
                let Some(l) = self.f.get(l, &[508]) else { continue };
                let (mut at, mut r) = (2, vec![]);
                for _ in 0..l.count(1) {
                    let (kind, list, n, way) = (l.id(at), l.id(at + 1), l.count(at + 2), l.id(at + 3) != 0);
                    at += 5 + 2 * l.count(at + 4);
                    if kind == 1 {
                        continue;
                    }
                    let known = self.edges.get(&(list, n)).copied();
                    let Some(id) = known.or_else(|| self.edge(list, n)) else { continue };
                    self.edges.insert((list, n), id);
                    r.push((id, way));
                }
                if !r.is_empty() {
                    loops.push(r);
                }
            }
            let s = self.f.skin(f.id(1));
            let mut turned = s.as_ref().is_some_and(|s| s.turned);
            let s = s.map(|s| s.skin.simple(&mut turned));
            let id = self.b.face(s, loops, !turned);
            out.push((id, (e.id(3 + 2 * k) == 0) != flip));
        }
        out
    }
    fn edge(&mut self, list: i64, n: usize) -> Option<u32> {
        let e = self.f.get(list, &[504]).filter(|e| n >= 1 && n <= e.count(1))?;
        let at = 2 + 5 * (n - 1);
        let (a, b) = (self.dot(e.id(at + 1), e.count(at + 2))?, self.dot(e.id(at + 3), e.count(at + 4))?);
        let c = self.f.single(e.id(at)).map_or(Curve::Line { o: [0.0; 3], d: [1.0, 0.0, 0.0] }, |b| b.c);
        Some(self.b.edge(c, a, b))
    }
}

/// Alle Körper und Flächen einer Datei in Millimetern.
pub fn read(d: &[u8], feat: u32) -> Result<Vec<Piece>, Error> {
    let f = parse(d).ok_or(Error::Damaged)?;
    const SOLID: i64 = 186;
    const SKINS: [i64; 7] = [144, 143, 108, 114, 118, 120, 128];
    // Alles, worauf ein anderer Eintrag baut, steht nicht für sich.
    let mut used: HashSet<i64> = HashSet::new();
    let mut groups: HashMap<i64, Vec<i64>> = HashMap::new();
    for (i, e) in &f.e {
        let l = match e.kind {
            186 => [vec![e.id(1)], e.ids(4, e.count(3), 2)].concat(),
            144 => vec![e.id(1)],
            143 => vec![e.id(2)],
            510 => vec![e.id(1)],
            308 => {
                let l = e.ids(4, e.count(3), 1);
                groups.insert(*i, l.clone());
                l
            }
            _ => vec![],
        };
        used.extend(l);
    }
    // Einbauten mit Lage; ohne sie steht jeder freie Eintrag einmal da.
    let mut list: Vec<(i64, Map, String)> = vec![];
    fn go(f: &File, groups: &HashMap<i64, Vec<i64>>, i: i64, m: &Map, name: &str, deep: usize, out: &mut Vec<(i64, Map, String)>) {
        let Some(e) = f.e.get(&i).filter(|e| !e.hidden() && deep < 30 && out.len() < 100_000) else { return };
        if e.kind != 408 {
            out.push((i, *m, name.into()));
            return;
        }
        let k = if e.num(5) > 0.0 { e.num(5) } else { 1.0 };
        let m = Map { t: e.v3(2), ..Map::scale([k; 3], [0.0; 3]) }.then(&f.map(e.map, 0)).then(m);
        let name = f.e.get(&e.id(1)).and_then(|d| if let Some(Arg::Text(t)) = d.v.get(2) { Some(t.clone()) } else { None }).unwrap_or_default();
        for j in groups.get(&e.id(1)).into_iter().flatten() {
            go(f, groups, *j, &m, &name, deep + 1, out);
        }
    }
    for (i, e) in &f.e {
        let own = e.kind == SOLID || e.kind == 408 || SKINS.contains(&e.kind) || e.kind == 122 || e.kind == 514;
        if own && !used.contains(i) && !(e.part() && e.kind != SOLID && e.kind != 144) {
            go(&f, &groups, *i, &Map::ONE, "", 0, &mut list);
        }
    }
    let color = |i: i64| -> Option<[u8; 3]> {
        let c = f.e.get(&i)?.color;
        if c < 0 {
            let e = f.get(-c, &[314])?;
            return Some([1, 2, 3].map(|k| (e.num(k).clamp(0.0, 100.0) * 2.55).round() as u8));
        }
        [[0, 0, 0], [255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0], [255, 0, 255], [0, 255, 255], [255, 255, 255]].get(usize::try_from(c).ok()?.checked_sub(1)?).copied()
    };
    let named = |i: i64| -> String {
        let Some(e) = f.e.get(&i) else { return String::new() };
        // Hinter den eigenen Werten folgen Verweise auf Eigenschaften, darunter der Name.
        let at = 4 + 2 * e.count(3);
        let at = at + 1 + e.count(at);
        let long = (e.kind == SOLID).then(|| e.ids(at + 1, e.count(at), 1)).into_iter().flatten().find_map(|p| match f.get(p, &[406]).filter(|p| p.form == 15)?.v.get(2) {
            Some(Arg::Text(t)) => Some(t.clone()),
            _ => None,
        });
        long.unwrap_or_else(|| e.label.clone())
    };
    // Größe aus allen Punkten, daraus der Abstand, bis zu dem Ränder zusammengehören.
    let all = f.e.values().filter_map(|e| match e.kind {
        110 => Some(vec![e.v3(1), e.v3(4)]),
        126 => { let (n, k) = (e.count(1), 8 + e.count(1) + e.count(2) + 2); Some(vec![e.v3(k + n), e.v3(k + n + 3 * n)]) }
        502 => Some((0..e.count(1)).map(|k| e.v3(2 + 3 * k)).collect()),
        _ => None,
    });
    let size = len(Bounds::of(all.flatten()).size());
    let size = if size.is_finite() && size > 0.0 { size } else { 100.0 / f.unit };
    let tol = (f.fine * 2.0).clamp(size * 1e-6, size * 2e-5);
    let mut out = vec![];
    let put = |solid: crate::solid::Solid, m: &Map, name: String, color: Option<[u8; 3]>, mended: bool| {
        // Verschiebungen stehen in der Einheit der Datei.
        let m = Map { t: mul(m.t, f.unit), ..*m };
        let solid = if m == Map::ONE { solid } else { solid.mapped(&m, |n| n) };
        Piece { name, solid, color, mended }
    };
    let mut made: HashMap<i64, Option<(crate::solid::Solid, bool)>> = HashMap::new();
    // Lose Flächen gehören zusammen, wenn sie dieselbe Lage und denselben Namen haben.
    let mut loose: Vec<(Map, String, Vec<i64>)> = vec![];
    for (i, m, name) in &list {
        let e = &f.e[i];
        if e.kind != SOLID {
            match loose.iter_mut().find(|l| l.0 == *m && l.1 == *name) {
                Some(l) => l.2.push(*i),
                None => loose.push((*m, name.clone(), vec![*i])),
            }
            continue;
        }
        let s = made.entry(*i).or_insert_with(|| {
            let mut k = Make { f: &f, b: Build::new(tol), edges: HashMap::new(), dots: HashMap::new() };
            let shells: Vec<_> = std::iter::once((e.id(1), e.id(2))).chain((0..e.count(3)).map(|v| (e.id(4 + 2 * v), e.id(5 + 2 * v)))).map(|(s, way)| k.shell(s, way == 0)).collect();
            k.b.solid(&shells, f.unit, feat).ok()
        });
        if let Some((s, bad)) = s {
            let own = named(*i);
            out.push(put(s.clone(), m, if name.is_empty() { own } else { name.clone() }, color(*i), *bad));
        }
    }
    for (m, name, l) in loose {
        let mut k = Make { f: &f, b: Build::new(tol), edges: HashMap::new(), dots: HashMap::new() };
        let (mut faces, mut from, mut lost) = (vec![], vec![], false);
        for i in l {
            if f.e[&i].kind == 514 {
                let l = k.shell(i, false);
                from.extend(l.iter().map(|_| i));
                faces.extend(l);
            } else if let Some(x) = k.patch(i) {
                faces.push((x, false));
                from.push(i);
            } else if matches!(f.e[&i].kind, 143 | 144) {
                lost = true;
            }
        }
        for (at, s, bad) in k.b.loose(&faces, f.unit, feat) {
            out.push(put(s, &m, name.clone(), color(from[at]), bad || lost));
        }
    }
    if out.is_empty() { Err(Error::Empty) } else { Ok(out) }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Schreibt eine Datei aus Einträgen: Art, Form, Lage, Status und Werte.
    fn file(unit: &str, l: &[(i64, i64, i64, &str, String)]) -> Vec<u8> {
        let mut out = format!("{:<72}S      1\n", "Test");
        let g = format!("1H,,1H;,4Htest,8Hteil.igs,4Hself,3H1.0,32,38,6,308,15,4Htest,1.,{unit},1,1.0,15H20260101.000000,1.0D-5,100.,4Hself,4Hself,11,0;");
        g.as_bytes().chunks(72).enumerate().for_each(|(i, c)| out += &format!("{:<72}G{:>7}\n", std::str::from_utf8(c).unwrap(), i + 1));
        let (mut d, mut p, mut n, mut dn) = (String::new(), String::new(), 1, 1);
        for (kind, form, map, status, v) in l {
            let v = format!("{kind},{v};");
            let c: Vec<&[u8]> = v.as_bytes().chunks(64).collect();
            d += &format!("{kind:>8}{n:>8}{:>8}{:>8}{:>8}{:>8}{map:>8}{:>8}{status}D{dn:>7}\n", 0, 0, 0, 0, 0);
            d += &format!("{kind:>8}{:>8}{:>8}{:>8}{form:>8}{:>16}{:>8}{:>8}D{:>7}\n", 0, 3, c.len(), "", "Teil", 0, dn + 1);
            for c in c {
                p += &format!("{:<64}{dn:>8}P{n:>7}\n", std::str::from_utf8(c).unwrap());
                n += 1;
            }
            dn += 2;
        }
        format!("{out}{d}{p}{:<72}T{:>7}\n", "S1", 1).into_bytes()
    }
    const FREE: &str = "00000000";
    const PART: &str = "00010000";
    #[test]
    fn loose_faces_become_a_solid() {
        // Becher aus gedrehter Linie und zwei Deckeln, in Zoll und verschoben; Ränder teils nur in der Parameterebene.
        let l = [
            (110, 0, 0, PART, "0.,0.,0.,0.,0.,1.".into()),
            (110, 0, 0, PART, "1.,0.,0.,1.,0.,2.".into()),
            (120, 0, 0, FREE, "1,3,0.D0,6.283185307179586".into()),
            (108, 0, 0, PART, "0.,0.,1.,0.,0,0.,0.,0.,0.".into()),
            (100, 0, 0, PART, "0.,0.,0.,1.,0.,1.,0.".into()),
            (142, 0, 0, PART, "0,7,0,9,2".into()),
            (144, 0, 0, FREE, "7,1,0,11".into()),
            // Deckel als Netz
            (128, 0, 0, PART, "1,1,1,1,0,0,1,0,0,0.,0.,1.,1.,0.,0.,1.,1.,1.,1.,1.,1.,-2.,-2.,2.,2.,-2.,2.,-2.,2.,2.,2.,2.,2.,0.,1.,0.,1.".into()),
            (100, 0, 0, PART, "2.,0.,0.,1.,0.,1.,0.".into()),
            (142, 0, 0, PART, "0,15,0,17,2".into()),
            (144, 0, 0, FREE, "15,1,0,19".into()),
        ];
        let p = read(&file("1,2HIN", &l), 1).unwrap();
        assert_eq!(p.len(), 1);
        let m = p[0].solid.mass();
        assert!((m.volume - std::f64::consts::PI * 2.0 * 25.4f64.powi(3)).abs() < 200.0 && !p[0].mended, "{} {}", m.volume, p[0].mended);
        assert_eq!(p[0].solid.faces.len(), 3);
        assert!(p[0].solid.faces.iter().all(|f| f.surf != crate::solid::Surf::Free), "{:?}", p[0].solid.faces);
        assert_eq!(p[0].color, Some([0, 255, 0]));
    }
    #[test]
    fn a_solid_with_its_shell_and_two_places() {
        let v: Vec<V3> = (0..8).map(|i| [f64::from(i & 1) * 2.0, f64::from(i >> 1 & 1) * 3.0, f64::from(i >> 2) * 4.0]).collect();
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let t = |p: V3| format!("{:?},{:?},{:?}", p[0], p[1], p[2]);
        let mut l: Vec<(i64, i64, i64, &str, String)> = vec![(502, 1, 0, PART, format!("8,{}", v.iter().map(|p| t(*p)).collect::<Vec<_>>().join(",")))];
        let mut edges: Vec<(usize, usize)> = vec![];
        for q in quads {
            for k in 0..4 {
                let (a, b) = (q[k], q[(k + 1) % 4]);
                if !edges.contains(&(b, a)) {
                    edges.push((a, b));
                }
            }
        }
        let mut list = vec![];
        for (a, b) in &edges {
            l.push((110, 0, 0, PART, format!("{},{}", t(v[*a]), t(v[*b]))));
            list.push(format!("{},1,{},1,{}", 2 * l.len() - 1, a + 1, b + 1));
        }
        l.push((504, 1, 0, PART, format!("{},{}", list.len(), list.join(","))));
        let el = 2 * l.len() - 1;
        let mut faces = vec![];
        for q in quads {
            let n = unit(cross(sub(v[q[1]], v[q[0]]), sub(v[q[2]], v[q[1]])));
            l.push((116, 0, 0, PART, t(v[q[0]])));
            l.push((123, 0, 0, PART, t(n)));
            let at = 2 * l.len() - 1;
            l.push((190, 0, 0, PART, format!("{},{at}", at - 2)));
            let e: Vec<String> = (0..4)
                .map(|k| {
                    let (a, b) = (q[k], q[(k + 1) % 4]);
                    let i = edges.iter().position(|e| *e == (a, b) || *e == (b, a)).unwrap();
                    format!("0,{el},{},{},0", i + 1, u8::from(edges[i] == (a, b)))
                })
                .collect();
            l.push((508, 1, 0, PART, format!("4,{}", e.join(","))));
            l.push((510, 1, 0, PART, format!("{},1,1,{}", at + 2, at + 4)));
            faces.push(format!("{},1", at + 6));
        }
        l.push((514, 1, 0, PART, format!("6,{}", faces.join(","))));
        l.push((186, 0, 0, PART, format!("{},1,0", 2 * l.len() - 1)));
        l.push((308, 0, 0, "00000200", format!("0,7HWuerfel,1,{}", 2 * l.len() - 1)));
        let d = 2 * l.len() - 1;
        l.push((408, 0, 0, FREE, format!("{d},0.,0.,0.,1.")));
        l.push((408, 0, 0, FREE, format!("{d},10.,0.,0.,2.")));
        let p = read(&file("2,2HMM", &l), 1).unwrap();
        assert_eq!(p.len(), 2);
        for (p, (vol, x)) in p.iter().zip([(24.0, 1.0), (192.0, 12.0)]) {
            let m = p.solid.mass();
            assert!((m.volume - vol).abs() < 1e-6 && (m.center[0] - x).abs() < 1e-6 && !p.mended, "{} {:?}", m.volume, m.center);
            assert_eq!((p.name.as_str(), p.solid.faces.len()), ("Wuerfel", 6));
        }
    }
    #[test]
    fn conics_and_broken_files() {
        let item = |s: &str| Item { kind: 104, form: 0, map: 0, color: 0, status: FREE.into(), label: String::new(), v: args(&format!("104,{s};"), ',', ';') };
        // Ellipse x²/4 + y² = 1, Parabel y = x² und Hyperbel x² − y² = 1
        for (s, f) in [
            ("0.25,0.,1.,0.,0.,-1.,3.,2.,0.,0.,1.", (|p: V3| p[0] * p[0] / 4.0 + p[1] * p[1] - 1.0) as fn(V3) -> f64),
            ("1.,0.,0.,0.,-1.,0.,3.,-1.,1.,2.,4.", |p| p[0] * p[0] - p[1]),
            ("1.,0.,-1.,0.,0.,-1.,3.,1.25,-.75,1.25,.75", |p| p[0] * p[0] - p[1] * p[1] - 1.0),
        ] {
            let c = conic(&item(s)).unwrap();
            for k in 0..=10 {
                let p = c.at(f64::from(k) / 10.0);
                assert!(f(p).abs() < 1e-9 && (p[2] - 3.0).abs() < 1e-9, "{s} {p:?}");
            }
        }
        assert!(matches!(read(b"kein IGES", 1), Err(Error::Damaged)));
        assert!(read(&file("2,2HMM", &[(144, 0, 0, FREE, "1,1,99999,1".into()), (186, 0, 0, FREE, "3,1,0".into()), (102, 0, 0, FREE, "1,5".into())]), 1).is_err());
    }
}
