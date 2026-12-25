//! Normteile mit passender Bohrung, Passstifte, Rippen und die beste Lage auf dem Druckbett.
//!
//! Alle Maße in Millimetern, nach den üblichen Normen gerundet auf das, was im Handel liegt.

use crate::Error;
use crate::make::{self, Loop, Region, Trace};
use crate::math::*;
use crate::sketch::{Id, Sketch};
use crate::solid::{Name, Op, Solid, boolean, ray_tri, unite};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stock {
    /// Zylinderkopf mit Innensechskant.
    #[default]
    Socket,
    /// Senkkopf mit Innensechskant.
    Flat,
    /// Sechskantschraube.
    Hex,
    Nut,
    Washer,
    /// Einpressmutter für warmes Einsetzen.
    Insert,
    Bearing,
}
impl Stock {
    pub const ALL: [Stock; 7] = [Stock::Socket, Stock::Flat, Stock::Hex, Stock::Nut, Stock::Washer, Stock::Insert, Stock::Bearing];
    pub fn screw(self) -> bool {
        matches!(self, Stock::Socket | Stock::Flat | Stock::Hex)
    }
    /// Lieferbare Größen.
    pub fn sizes(self) -> Vec<&'static str> {
        match self {
            Stock::Bearing => BEARINGS.iter().map(|b| b.0).collect(),
            Stock::Insert => METRIC.iter().filter(|m| m.insert.is_some()).map(|m| m.name).collect(),
            _ => METRIC.iter().map(|m| m.name).collect(),
        }
    }
}
/// Maße zu einem metrischen Gewinde.
pub struct Metric {
    pub name: &'static str,
    pub d: f64,
    pub pitch: f64,
    /// Durchgangsloch.
    pub free: f64,
    /// Zylinderkopf: Durchmesser, Höhe, Schlüsselweite.
    pub socket: [f64; 3],
    /// Senkkopf: Durchmesser und Schlüsselweite.
    pub flat: [f64; 2],
    /// Schlüsselweite von Sechskantschraube und Mutter, Kopfhöhe, Mutterhöhe.
    pub hex: [f64; 3],
    /// Scheibe: innen, außen, Dicke.
    pub washer: [f64; 3],
    /// Einpressmutter: außen, Länge, Loch.
    pub insert: Option<[f64; 3]>,
}
macro_rules! metric {
    ($($n:literal $d:literal $p:literal $free:literal $s:expr, $f:expr, $h:expr, $w:expr, $i:expr;)*) => {
        [$(Metric { name: $n, d: $d, pitch: $p, free: $free, socket: $s, flat: $f, hex: $h, washer: $w, insert: $i }),*]
    };
}
pub const METRIC: [Metric; 8] = metric! {
    "M2" 2.0 0.4 2.4 [3.8, 2.0, 1.5], [3.8, 1.25], [4.0, 1.4, 1.6], [2.2, 5.0, 0.3], Some([3.6, 4.0, 3.2]);
    "M2.5" 2.5 0.45 2.9 [4.5, 2.5, 2.0], [4.7, 1.5], [5.0, 1.7, 2.0], [2.7, 6.0, 0.5], Some([4.6, 5.7, 4.0]);
    "M3" 3.0 0.5 3.4 [5.5, 3.0, 2.5], [6.0, 2.0], [5.5, 2.0, 2.4], [3.2, 7.0, 0.5], Some([4.6, 5.7, 4.0]);
    "M4" 4.0 0.7 4.5 [7.0, 4.0, 3.0], [8.0, 2.5], [7.0, 2.8, 3.2], [4.3, 9.0, 0.8], Some([6.3, 8.1, 5.6]);
    "M5" 5.0 0.8 5.5 [8.5, 5.0, 4.0], [10.0, 3.0], [8.0, 3.5, 4.7], [5.3, 10.0, 1.0], Some([7.1, 9.5, 6.4]);
    "M6" 6.0 1.0 6.6 [10.0, 6.0, 5.0], [12.0, 4.0], [10.0, 4.0, 5.2], [6.4, 12.0, 1.6], Some([8.7, 12.7, 8.0]);
    "M8" 8.0 1.25 9.0 [13.0, 8.0, 6.0], [16.0, 5.0], [13.0, 5.3, 6.8], [8.4, 16.0, 1.6], Some([10.1, 12.7, 9.6]);
    "M10" 10.0 1.5 11.0 [16.0, 10.0, 8.0], [20.0, 6.0], [16.0, 6.4, 8.4], [10.5, 20.0, 2.0], None;
};
/// Kugellager: Name, Bohrung, außen, Breite.
pub const BEARINGS: [(&str, f64, f64, f64); 12] = [
    ("623", 3.0, 10.0, 4.0),
    ("624", 4.0, 13.0, 5.0),
    ("625", 5.0, 16.0, 5.0),
    ("MR105", 5.0, 10.0, 4.0),
    ("626", 6.0, 19.0, 6.0),
    ("608", 8.0, 22.0, 7.0),
    ("688", 8.0, 16.0, 5.0),
    ("LM8UU", 8.0, 15.0, 24.0),
    ("6000", 10.0, 26.0, 8.0),
    ("6800", 10.0, 19.0, 5.0),
    ("6001", 12.0, 28.0, 8.0),
    ("6002", 15.0, 32.0, 9.0),
];
pub fn metric(name: &str) -> Option<&'static Metric> {
    METRIC.iter().find(|m| m.name.eq_ignore_ascii_case(name.trim()))
}

/// Ein Normteil an einer Stelle; z zeigt in den Körper, bei 0 liegt dessen Oberfläche.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item<'a> {
    pub kind: Stock,
    pub size: &'a str,
    /// Schraubenlänge.
    pub len: f64,
    /// Bündig versenkt statt aufgesetzt.
    pub sunk: bool,
    /// Echtes Gewinde statt glattem Schaft.
    pub thread: bool,
    /// Zugabe zu Bohrungen und Taschen.
    pub play: f64,
}
fn hexagon(s: f64) -> Loop {
    let r = s / 3f64.sqrt();
    Loop::polygon((0..6).map(|i| polar([0.0; 2], r, PI / 3.0 * i as f64)).collect())
}
fn disc(d: f64) -> Loop {
    Loop::circle([0.0; 2], d / 2.0, 1)
}
/// Drehteil aus Paaren von Radius und Höhe.
fn lathe(f: &Frame, p: Vec<V2>, feat: u32) -> Result<Solid, Error> {
    make::revolve(&Region::new(Loop::polygon(p), vec![]), &Frame { o: f.o, x: f.x, y: f.n() }, [0.0; 2], [0.0, 1.0], 0.0, 360.0, feat)
}
fn bar(f: &Frame, l: Loop, h: [f64; 2], feat: u32) -> Result<Solid, Error> {
    make::prism(&Region::new(l, vec![]), f, h, 0.0, feat)
}
fn join(list: Vec<Solid>) -> Result<Solid, Error> {
    unite(&list.into_iter().map(Arc::new).collect::<Vec<_>>())
}
/// Flächen eines Teils einem eigenen Nummernkreis zuordnen, damit Verweise eindeutig bleiben.
pub(crate) fn block(mut s: Solid, k: u32) -> Solid {
    s.faces.iter_mut().for_each(|f| f.name.part += k << 16);
    s
}
impl Item<'_> {
    /// Das Teil selbst.
    pub fn solid(&self, f: &Frame, feat: u32) -> Result<Solid, Error> {
        if self.kind == Stock::Bearing {
            let (_, d, big, w) = *BEARINGS.iter().find(|b| b.0 == self.size).ok_or(Error::Size)?;
            let h = if self.sunk { [0.0, w] } else { [-w, 0.0] };
            // Zwei Ringe mit einer Nut dazwischen, damit man sieht, was sich dreht.
            let ring = Region::new(disc(big), vec![Loop::circle([0.0; 2], d / 2.0, 2)]);
            let s = make::prism(&ring, f, h, 0.0, feat)?;
            let (a, b) = (d + (big - d) * 0.3, big - (big - d) * 0.25);
            let deep = (w * 0.08).min(0.5);
            let groove = Region::new(disc(b), vec![Loop::circle([0.0; 2], a / 2.0, 2)]);
            let cut = join(vec![block(make::prism(&groove, f, [h[0] - 1.0, h[0] + deep], 0.0, feat)?, 1), block(make::prism(&groove, f, [h[1] - deep, h[1] + 1.0], 0.0, feat)?, 2)])?;
            return boolean(&s, &cut, Op::Cut);
        }
        let m = metric(self.size).ok_or(Error::Size)?;
        let put = |h: f64| if self.sunk { [0.0, h] } else { [-h, 0.0] };
        match self.kind {
            Stock::Nut => {
                let h = put(m.hex[2]);
                let core = if self.thread { make::thread_rod(f, m.d + 0.1, m.pitch, false, [h[0] - 1.0, h[1] + 1.0], feat)? } else { bar(f, disc(m.d), [h[0] - 1.0, h[1] + 1.0], feat)? };
                boolean(&bar(f, hexagon(m.hex[0]), h, feat)?, &block(core, 1), Op::Cut)
            }
            Stock::Washer => make::prism(&Region::new(disc(m.washer[1]), vec![Loop::circle([0.0; 2], m.washer[0] / 2.0, 2)]), f, put(m.washer[2]), 0.0, feat),
            Stock::Insert => {
                let [d, l, _] = m.insert.ok_or(Error::Size)?;
                // Zwei Rändel mit einer Einschnürung.
                let (r, n, i) = (d / 2.0, d / 2.0 * 0.88, m.d / 2.0);
                lathe(f, vec![[i, 0.0], [r, 0.0], [r, l * 0.4], [n, l * 0.45], [n, l * 0.55], [r, l * 0.6], [r, l * 0.85], [n, l], [i, l]], feat)
            }
            _ => {
                if self.len <= 0.0 || self.len > 1000.0 {
                    return Err(Error::Size);
                }
                let (r, top) = (m.d / 2.0, self.head(m));
                let end = self.end(m);
                // Eine Senkkopfschraube misst man mit Kopf.
                let from = if self.kind == Stock::Flat { top[0] + (m.flat[0] - m.d) / 2.0 } else { top[1] };
                let shaft = if self.thread {
                    make::thread_rod(f, m.d, m.pitch, false, [from - 0.01, end], feat)?
                } else {
                    let c = (m.pitch * 0.6).min(self.len / 2.0);
                    lathe(f, vec![[0.0, from - 0.01], [r, from - 0.01], [r, end - c], [r - c, end], [0.0, end]], feat)?
                };
                let head = match self.kind {
                    Stock::Socket => bar(f, disc(m.socket[0]), top, feat)?,
                    Stock::Hex => bar(f, hexagon(m.hex[0]), top, feat)?,
                    _ => {
                        let k = (m.flat[0] - m.d) / 2.0;
                        lathe(f, vec![[0.0, top[0]], [m.flat[0] / 2.0, top[0]], [r, top[0] + k], [0.0, top[0] + k]], feat)?
                    }
                };
                let s = join(vec![block(shaft, 1), block(head, 2)])?;
                let (key, deep) = match self.kind {
                    Stock::Socket => (m.socket[2], m.socket[1] * 0.55),
                    Stock::Flat => (m.flat[1], (m.flat[0] - m.d) * 0.35),
                    _ => return Ok(s),
                };
                boolean(&s, &block(bar(f, hexagon(key), [top[0] - 1.0, top[0] + deep], feat)?, 3), Op::Cut)
            }
        }
    }
    /// Unter- und Oberkante des Kopfes.
    fn head(&self, m: &Metric) -> [f64; 2] {
        let h = match self.kind {
            Stock::Socket => m.socket[1],
            Stock::Hex => m.hex[1],
            // Der Kegel sitzt immer in der Fläche.
            _ => return [0.0, (m.flat[0] - m.d) / 2.0],
        };
        if self.sunk { [0.0, h] } else { [-h, 0.0] }
    }
    fn end(&self, m: &Metric) -> f64 {
        if self.kind == Stock::Flat { self.len } else { self.head(m)[1] + self.len }
    }
    /// Alles, was für das Teil aus dem Körper muss. `through` ist die Tiefe bis hinter den Körper.
    pub fn bore(&self, f: &Frame, through: f64, feat: u32) -> Result<Solid, Error> {
        const UP: f64 = 0.02;
        let hole = |d: f64, h: f64, k: u32| -> Result<Solid, Error> { Ok(block(bar(f, disc(d), [-UP, h], feat)?, k)) };
        let all = through.max(1.0);
        if self.kind == Stock::Bearing {
            let (_, d, big, w) = *BEARINGS.iter().find(|b| b.0 == self.size).ok_or(Error::Size)?;
            // Eine Schulter hält den Außenring, der Innenring läuft frei.
            let free = d + (big - d) * 0.6;
            return join(vec![hole(big + self.play, if self.sunk { w } else { UP }, 1)?, hole(free, all, 2)?]);
        }
        let m = metric(self.size).ok_or(Error::Size)?;
        let free = m.free + self.play;
        let mut list = vec![];
        match self.kind {
            Stock::Insert => {
                let [_, l, d] = m.insert.ok_or(Error::Size)?;
                return hole(d + self.play, l + 1.0, 1);
            }
            Stock::Nut => {
                list.push(hole(free, all, 1)?);
                if self.sunk {
                    list.push(block(bar(f, hexagon(m.hex[0] + 0.2 + self.play), [-UP, m.hex[2]], feat)?, 2));
                }
            }
            Stock::Washer => {
                list.push(hole(free, all, 1)?);
                if self.sunk {
                    list.push(hole(m.washer[1] + 0.4 + self.play, m.washer[2], 2)?);
                }
            }
            Stock::Flat => {
                let r = (m.flat[0] + 0.3 + self.play) / 2.0;
                list.push(hole(free, (self.end(m) + 0.5).min(all), 1)?);
                list.push(block(lathe(f, vec![[0.0, -UP], [r, -UP], [r, 0.0], [0.0, r]], feat)?, 2));
            }
            _ => {
                list.push(hole(free, (self.end(m) + 0.5).min(all), 1)?);
                if self.sunk {
                    // Platz für den Schlüssel: Eine Sechskantschraube braucht eine runde Tasche.
                    let (d, h) = if self.kind == Stock::Hex { (m.hex[0] * 1.35, m.hex[1]) } else { (m.socket[0] + 0.5, m.socket[1]) };
                    list.push(hole(d + self.play, h, 2)?);
                }
            }
        }
        join(list)
    }
}

/// Verbindung zweier Hälften nach dem Trennen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinKind {
    /// Löcher auf beiden Seiten und lose Stifte.
    #[default]
    Loose,
    /// Zapfen an der einen, Loch in der anderen Hälfte.
    Fixed,
    /// Nur Löcher, etwa für gekaufte Stifte oder Magnete.
    Holes,
}
/// Setzt bis zu `n` Verbinder in eine Schnittfläche. `a` liegt auf der Seite der Normalen von `f`.
pub fn pin(a: &Solid, b: &Solid, f: &Frame, cut: Name, n: usize, size: [f64; 3], kind: PinKind) -> Result<([Solid; 2], Vec<Solid>), Error> {
    let [d, depth, play] = size;
    if d <= 0.2 || depth <= 0.4 || play < 0.0 || n == 0 || n > 50 {
        return Err(Error::Size);
    }
    let tris: Vec<[V3; 3]> = (0..a.tris.len()).filter(|i| a.faces[a.of[*i] as usize].name == cut).map(|i| a.tri(i)).collect();
    let feat = cut.feat;
    let r = d / 2.0;
    let mut spots = vec![];
    for s in islands(&tris.iter().map(|t| t.map(|p| f.to2(p))).collect::<Vec<_>>()) {
        // Unter der Schnittfläche muss auf ganzer Tiefe Material sein.
        let fits = |p: V2| {
            [(a, 1.0), (b, -1.0)].iter().all(|(s, k)| {
                bar(f, Loop::circle(p, r + 0.8, 0), [0.01 * k, (depth + 0.8) * k], feat).is_ok_and(|t| {
                    let want = t.mass().volume;
                    boolean(&t, s, Op::Intersect).is_ok_and(|x| x.mass().volume > want * 0.999)
                })
            })
        };
        spots.extend(spread(&s, r + 0.8, n, &fits));
    }
    if spots.is_empty() {
        return Err(Error::NoRoom);
    }
    let bevel = (d * 0.12).min(depth * 0.3);
    let peg = |p: V2, lo: f64, hi: f64, r: f64, ends: [bool; 2]| {
        let at = Frame { o: f.at(p), ..*f };
        let c = ends.map(|e| if e { bevel } else { 0.0 });
        let mut l = vec![[0.0, lo], [r - c[0], lo], [r, lo + c[0]], [r, hi - c[1]], [r - c[1], hi], [0.0, hi]];
        l.dedup_by(|a, b| dist2(*a, *b) < 1e-9);
        lathe(&at, l, feat)
    };
    let (mut holes, mut pegs, mut loose) = (vec![], vec![], vec![]);
    for (i, p) in spots.iter().enumerate() {
        let k = i as u32 + 2;
        match kind {
            PinKind::Fixed => {
                holes.push(block(peg(*p, -depth, 0.01, r + play / 2.0, [false; 2])?, k));
                pegs.push(block(peg(*p, 0.3 - depth, 0.01, r, [true, false])?, k));
            }
            _ => {
                holes.push(block(peg(*p, -depth, depth, r + play / 2.0, [false; 2])?, k));
                if kind == PinKind::Loose {
                    loose.push(block(peg(*p, 0.3 - depth, depth - 0.3, r, [true; 2])?, k));
                }
            }
        }
    }
    let holes = join(holes)?;
    let b = boolean(b, &holes, Op::Cut)?;
    let a = if kind == PinKind::Fixed { boolean(a, &join(pegs)?, Op::Join)? } else { boolean(a, &holes, Op::Cut)? };
    Ok(([a, b], loose))
}
/// Dreiecke nach zusammenhängenden Flächen geordnet.
fn islands(t: &[[V2; 3]]) -> Vec<Vec<[V2; 3]>> {
    let mut group: Vec<usize> = (0..t.len()).collect();
    fn root(g: &mut [usize], mut i: usize) -> usize {
        while g[i] != i {
            g[i] = g[g[i]];
            i = g[i];
        }
        i
    }
    let mut seen: HashMap<[i64; 2], usize> = HashMap::new();
    for (i, t) in t.iter().enumerate() {
        for p in t {
            let k = p.map(|v| (v * 1e4).round() as i64);
            let j = *seen.entry(k).or_insert(i);
            let (a, b) = (root(&mut group, i), root(&mut group, j));
            group[a] = b;
        }
    }
    let mut out: std::collections::BTreeMap<usize, Vec<[V2; 3]>> = Default::default();
    for (i, t) in t.iter().enumerate() {
        out.entry(root(&mut group, i)).or_default().push(*t);
    }
    out.into_values().collect()
}
/// Verteilt Stellen möglichst weit auseinander, alle mit Abstand zum Rand.
fn spread(t: &[[V2; 3]], gap: f64, n: usize, fits: &dyn Fn(V2) -> bool) -> Vec<V2> {
    let key = |p: V2| p.map(|v| (v * 1e4).round() as i64);
    let mut rim: HashMap<_, (V2, V2, usize)> = HashMap::new();
    for t in t {
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            let k = if key(a) < key(b) { (key(a), key(b)) } else { (key(b), key(a)) };
            rim.entry(k).or_insert((a, b, 0)).2 += 1;
        }
    }
    let rim: Vec<(V2, V2)> = rim.into_values().filter(|e| e.2 == 1).map(|e| (e.0, e.1)).collect();
    let b = Bounds::of(t.iter().flatten().map(|p| [p[0], p[1], 0.0]));
    let area: f64 = t.iter().map(|t| make::area2(t).abs()).sum();
    // Raster um die Mitte, damit symmetrische Flächen symmetrische Stellen bekommen.
    let step = (area.sqrt() / 40.0).max(gap / 4.0).max(b.size()[0].max(b.size()[1]) / 160.0);
    let (nx, ny) = ((b.size()[0] / 2.0 / step) as i32, (b.size()[1] / 2.0 / step) as i32);
    let mut all: Vec<(V2, f64)> = vec![];
    for y in -ny..=ny {
        for x in -nx..=nx {
            let p = [b.center()[0] + x as f64 * step, b.center()[1] + y as f64 * step];
            if !t.iter().any(|t| crate::make::inside(t, p)) {
                continue;
            }
            let d = rim.iter().map(|(a, b)| crate::sketch::seg_dist(*a, *b, p)).fold(f64::INFINITY, f64::min);
            if d >= gap {
                all.push((p, d));
            }
        }
    }
    let mut out: Vec<V2> = vec![];
    let mid = [b.center()[0], b.center()[1]];
    while out.len() < n && !all.is_empty() {
        let score = |p: V2, d: f64| match out.len() {
            0 if n == 1 => d,
            0 => dist2(p, mid) + d.min(gap * 2.0),
            _ => out.iter().map(|o| dist2(*o, p)).fold(f64::INFINITY, f64::min) + d.min(gap * 2.0) * 0.5,
        };
        let i = (0..all.len()).max_by(|a, b| score(all[*a].0, all[*a].1).total_cmp(&score(all[*b].0, all[*b].1))).unwrap_or(0);
        let (p, _) = all.swap_remove(i);
        if out.iter().any(|o| dist2(*o, p) < gap * 2.5) {
            break;
        }
        if fits(p) {
            out.push(p);
        } else {
            all.retain(|q| dist2(q.0, p) > step * 2.5);
        }
    }
    out
}
/// Ebenen, an denen ein Körper zerteilt werden muss, damit jedes Stück in den Bauraum passt.
pub fn cuts(b: &Bounds, room: V3) -> Vec<Frame> {
    let mut v = vec![];
    for k in 0..3 {
        let n = (b.size()[k] / room[k].max(1.0) - 1e-6).ceil().clamp(1.0, 50.0) as usize;
        for i in 1..n {
            let mut o = b.center();
            o[k] = b.min[k] + b.size()[k] * i as f64 / n as f64;
            let mut d = [0.0; 3];
            d[k] = 1.0;
            v.push(Frame::on(o, d));
        }
    }
    v
}

/// Liegt ein Punkt im Körper?
pub fn holds(s: &Solid, p: V3) -> bool {
    // Schräge Richtung, damit der Strahl keine Kanten trifft.
    let d = unit([0.267_31, 0.534_17, 0.802_93]);
    (0..s.tris.len()).filter(|i| ray_tri(p, d, s.tri(*i)).is_some()).count() % 2 == 1
}
/// Rippe in der Skizzenebene oder Steg quer dazu; füllt vom Linienzug bis zum Körper.
pub fn rib(host: &Solid, s: &Sketch, f: &Frame, ids: &[Id], t: f64, side: f64, flip: bool, web: bool, feat: u32) -> Result<Solid, Error> {
    if t <= 1e-6 {
        return Err(Error::Thickness);
    }
    let hb = host.bounds();
    let far = len(hb.size()) * 2.0 + dist(hb.center(), f.o) + 10.0;
    let sign = if flip { -1.0 } else { 1.0 };
    let mut out: Vec<Arc<Solid>> = vec![];
    let mut rest: Vec<Id> = ids.to_vec();
    while !rest.is_empty() {
        let run = s.run(&rest);
        rest.retain(|i| !run.contains(i));
        let line = s.polyline(&run)?;
        let closed = line.1;
        if closed && !web {
            return Err(Error::Pick);
        }
        let p = line.0;
        let n = p.len();
        let dir2 = mul2(perp(unit2(sub2(p[n - 1], p[0]))), sign);
        let mut done = Err(Error::OpenRib);
        for ext in [true, false] {
            if ext && closed {
                continue;
            }
            let mut q = p.clone();
            if ext {
                q[0] = add2(p[0], mul2(unit2(sub2(p[0], p[1])), far));
                q[n - 1] = add2(p[n - 1], mul2(unit2(sub2(p[n - 1], p[n - 2])), far));
            }
            let tool = if web {
                let mut w = Sketch::default();
                let v: Vec<Id> = q.iter().map(|p| w.point(*p)).collect();
                let lines: Vec<Id> = (0..if closed { n } else { n - 1 }).map(|i| w.add(crate::sketch::Shape::Line { a: v[i], b: v[(i + 1) % n] })).collect();
                let bands = w.bands(&lines, t, side)?;
                let list = bands.iter().map(|r| make::prism(r, f, [0.0, far * sign], 0.0, feat)).collect::<Result<Vec<_>, _>>()?;
                join(list)
            } else {
                let mut l = q.clone();
                l.extend(q.iter().rev().map(|p| add2(*p, mul2(dir2, far * 2.0))));
                let mut l = Loop::polygon(l);
                l.src.iter_mut().for_each(|s| s.1 = Trace::Line);
                make::prism(&Region::new(l, vec![]), f, [(side - 1.0) * t / 2.0, (side + 1.0) * t / 2.0], 0.0, feat)
            };
            let Ok(tool) = tool.and_then(|t| boolean(&t, host, Op::Cut)) else { continue };
            // Behalten, was an der gezeichneten Linie hängt.
            let n3 = mul(f.n(), sign);
            let seeds: Vec<V3> = p
                .windows(2)
                .flat_map(|w| [0.25, 0.5, 0.75].map(|k| lerp2(w[0], w[1], k)))
                .map(|q| if web { mad(f.at(q), n3, 0.013) } else { f.up(add2(q, mul2(dir2, 0.013)), side * t / 2.0) })
                .collect();
            let parts: Vec<Solid> = tool.split_parts()?.into_iter().filter(|s| seeds.iter().any(|p| holds(s, *p))).collect();
            let mut room = hb;
            p.iter().for_each(|q| room.add(f.at(*q)));
            let open = parts.iter().any(|s| {
                let b = s.bounds();
                (0..3).any(|k| b.min[k] < room.min[k] - t - 0.5 || b.max[k] > room.max[k] + t + 0.5)
            });
            if !parts.is_empty() && !open {
                done = join(parts);
                break;
            }
        }
        out.push(Arc::new(done?));
    }
    if out.is_empty() { Err(Error::Empty) } else { unite(&out) }
}

/// Mögliche Lage auf dem Druckbett.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Richtung im Körper, die nach unten zeigen soll.
    pub down: V3,
    pub overhang: f64,
    pub bed: f64,
    pub height: f64,
    pub fits: bool,
    /// Kleiner ist besser.
    pub score: f64,
}
/// Drehung, die `down` nach unten bringt.
pub fn lay(down: V3, o: V3) -> Map {
    let z = [0.0, 0.0, -1.0];
    let n = unit(down);
    let c = dot(n, z).clamp(-1.0, 1.0);
    if c > 0.999_999_9 {
        return Map::ONE;
    }
    Map::turn(o, if c < -0.999_999 { [1.0, 0.0, 0.0] } else { cross(n, z) }, c.acos())
}
/// Beste Lagen zuerst: wenig Überhang, viel Auflage, geringe Höhe.
pub fn poses(s: &Solid, limit: f64, room: V3) -> Vec<Pose> {
    use rayon::prelude::*;
    let tri: Vec<([V3; 3], V3, f64)> = (0..s.tris.len())
        .map(|i| {
            let t = s.tri(i);
            (t, s.tri_normal(i), len(cross(sub(t[1], t[0]), sub(t[2], t[0]))) / 2.0)
        })
        .collect();
    let total: f64 = tri.iter().map(|t| t.2).sum();
    if total <= 0.0 {
        return vec![];
    }
    // Auflegen lässt sich ein Körper nur auf Seiten seiner Hülle.
    let mut sides: Vec<(V3, f64)> = vec![];
    for (n, a) in crate::solid::hull_sides(&s.verts) {
        match sides.iter_mut().find(|x| dot(x.0, n) > 0.999_9) {
            Some(x) => x.1 += a,
            None => sides.push((n, a)),
        }
    }
    sides.sort_by(|a, b| b.1.total_cmp(&a.1));
    sides.truncate(60);
    for k in 0..3 {
        for w in [-1.0, 1.0] {
            let mut d = [0.0; 3];
            d[k] = w;
            if !sides.iter().any(|s| dot(s.0, d) > 0.999_9) {
                sides.push((d, 0.0));
            }
        }
    }
    let sin = limit.to_radians().sin();
    let mut out: Vec<Pose> = sides
        .par_iter()
        .map(|(down, _)| {
            let h = |p: &V3| -dot(*p, *down);
            let (lo, hi) = s.verts.iter().map(h).fold((f64::INFINITY, f64::NEG_INFINITY), |x, v| (x.0.min(v), x.1.max(v)));
            let (mut over, mut bed, mut prop) = (0.0, 0.0, 0.0);
            for (t, n, a) in &tri {
                let k = dot(*n, *down);
                let top = t.iter().map(h).fold(f64::NEG_INFINITY, f64::max);
                if top < lo + 0.05 {
                    bed += a * k.max(0.0);
                } else if k > sin + 1e-6 {
                    over += a;
                    prop += a * k * (t.iter().map(h).sum::<f64>() / 3.0 - lo);
                }
            }
            let m = lay(*down, [0.0; 3]);
            let size = Bounds::of(s.verts.iter().map(|p| m.at(*p))).size();
            // Ums Hochachsdrehen darf man das Teil auch quer legen.
            let fits = size[2] <= room[2] + 1e-6 && ((size[0] <= room[0] + 1e-6 && size[1] <= room[1] + 1e-6) || (size[1] <= room[0] + 1e-6 && size[0] <= room[1] + 1e-6));
            let base = total.sqrt();
            // Wackelige Lagen kosten: kleine Auflage bei großer Höhe.
            let shaky = (hi - lo) / bed.max(total * 1e-4).sqrt();
            let score = over / total * 4.0 + prop / (total * base) * 6.0 + (hi - lo) / base * 0.25 + shaky * 0.05 - bed / total * 0.8 + if fits { 0.0 } else { 100.0 };
            Pose { down: *down, overhang: over, bed, height: hi - lo, fits, score }
        })
        .collect();
    out.sort_by(|a, b| a.score.total_cmp(&b.score));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};
    use crate::sketch::At;

    fn vol(s: &Solid) -> f64 {
        s.mass().volume
    }
    fn near(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() < tol, "{a} statt {b}");
    }

    #[test]
    fn every_stock_part_closes_and_fits_its_bore() {
        let f = Frame::on([0.0, 0.0, 20.0], [0.0, 0.0, -1.0]);
        let block = primitive(Prim::Box, [60.0, 60.0, 20.0], &Frame::XY, 1).unwrap();
        for kind in Stock::ALL {
            for size in kind.sizes() {
                for sunk in [true, false] {
                    let i = Item { kind, size, len: 12.0, sunk, thread: false, play: 0.2 };
                    let s = i.solid(&f, 2).unwrap_or_else(|e| panic!("{kind:?} {size}: {e}"));
                    assert!(s.check().is_ok() && s.parts() == 1 && vol(&s) > 1.0, "{kind:?} {size}");
                    let b = boolean(&block, &i.bore(&f, 21.0, 2).unwrap(), Op::Cut).unwrap();
                    assert!(vol(&b) < vol(&block) - 1.0);
                    // Nur das warm eingesetzte Teil braucht Übermaß.
                    if kind != Stock::Insert {
                        near(crate::inspect::overlap(&s, &b), 0.0, 1e-6);
                    }
                }
            }
        }
        let i = Item { kind: Stock::Socket, size: "M6", len: 20.0, sunk: false, thread: true, play: 0.0 };
        let b = i.solid(&f, 1).unwrap().bounds();
        near(b.max[2], 26.0, 1e-3);
        near(b.min[2], 0.0, 1e-3);
        assert!(Item { size: "M7", ..i }.solid(&f, 1).is_err());
    }
    #[test]
    fn halves_get_pins() {
        let s = primitive(Prim::Box, [80.0, 20.0, 20.0], &Frame::XY, 1).unwrap();
        let f = Frame::YZ;
        let cut = Name { feat: 5, part: 1, copy: 0 };
        let [a, b] = s.cut_plane(&f, cut).unwrap();
        let (r, loose) = pin(&a, &b, &f, cut, 2, [5.0, 6.0, 0.2], PinKind::Loose).unwrap();
        assert_eq!(loose.len(), 2);
        let hole = PI * 2.6 * 2.6 * 6.0 * 2.0;
        near(vol(&r[0]), 16000.0 - hole, 3.0);
        near(vol(&r[1]), 16000.0 - hole, 3.0);
        loose.iter().for_each(|p| near(crate::inspect::overlap(p, &r[0]) + crate::inspect::overlap(p, &r[1]), 0.0, 1e-6));
        let (r, loose) = pin(&a, &b, &f, cut, 1, [5.0, 6.0, 0.2], PinKind::Fixed).unwrap();
        assert!(loose.is_empty() && vol(&r[0]) > 16050.0 && vol(&r[1]) < 15900.0);
        near(crate::inspect::overlap(&r[0], &r[1]), 0.0, 1e-6);
        assert_eq!(pin(&a, &b, &f, cut, 1, [25.0, 6.0, 0.2], PinKind::Holes).err(), Some(Error::NoRoom));
        assert_eq!(cuts(&s.bounds(), [30.0, 50.0, 50.0]).len(), 2);
    }
    #[test]
    fn ribs_and_webs_reach_the_body() {
        // Winkel aus Boden und Wand.
        let a = primitive(Prim::Box, [40.0, 20.0, 4.0], &Frame::XY, 1).unwrap();
        let b = primitive(Prim::Box, [4.0, 20.0, 40.0], &Frame { o: [-18.0, 0.0, 0.0], ..Frame::XY }, 1).unwrap();
        let l = boolean(&a, &b, Op::Join).unwrap();
        let mut s = Sketch::default();
        let i = s.add_line([-16.0, 24.0], [4.0, 4.0]);
        let r = [false, true].map(|x| rib(&l, &s, &Frame::XZ, &[i], 3.0, 0.0, x, false, 2));
        let ok: Vec<&Solid> = r.iter().flatten().collect();
        assert_eq!(ok.len(), 1);
        near(vol(ok[0]), 20.0 * 20.0 / 2.0 * 3.0, 1e-3);
        // Zu kurz gezeichnet: Die Linie wird bis zum Körper verlängert.
        let mut s = Sketch::default();
        let i = s.add_line([-13.0, 21.0], [1.0, 7.0]);
        near([false, true].iter().find_map(|x| rib(&l, &s, &Frame::XZ, &[i], 3.0, 0.0, *x, false, 2).ok()).map_or(0.0, |s| vol(&s)), 600.0, 1e-3);
        // Schale mit Steg.
        let o = primitive(Prim::Box, [40.0, 40.0, 20.0], &Frame::XY, 1).unwrap();
        let c = primitive(Prim::Box, [36.0, 36.0, 20.0], &Frame::XY.shifted(2.0), 1).unwrap();
        let tray = boolean(&o, &c, Op::Cut).unwrap();
        let mut s = Sketch::default();
        let i = s.add_line(At::New([-10.0, 0.0]), At::New([10.0, 0.0]));
        near(vol(&rib(&tray, &s, &Frame::XY.shifted(12.0), &[i], 2.0, 0.0, true, true, 2).unwrap()), 36.0 * 10.0 * 2.0, 1e-3);
        assert_eq!(rib(&tray, &s, &Frame::XY.shifted(12.0), &[i], 2.0, 0.0, false, true, 2).err(), Some(Error::OpenRib));
    }
    #[test]
    fn mushroom_prints_upside_down() {
        let a = primitive(Prim::Box, [10.0, 10.0, 20.0], &Frame::XY, 1).unwrap();
        let cap = primitive(Prim::Cylinder, [40.0, 4.0, 0.0], &Frame::XY.shifted(20.0), 2).unwrap();
        let p = poses(&boolean(&a, &cap, Op::Join).unwrap(), 45.0, [220.0; 3]);
        assert!(p[0].down[2] > 0.999 && p[0].overhang < 1e-6 && p[0].bed > 1200.0, "{:?}", p[0]);
        assert!(p.iter().any(|x| x.down[2] < -0.999 && x.overhang > 1000.0));
    }
}
