//! Laser und Schneidplotter: Schnittbreite ausgleichen, von innen nach außen ordnen, gravieren und ausgeben.

use crate::area::{Area, start_near};
use crate::gcode::{Writer, num, plain};
use crate::make::{area2, inside};
use crate::math::*;
use crate::nest::Drawing;
use serde::{Deserialize, Serialize};
use std::fmt::Write;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Out {
    /// G-Code mit Leistung über S.
    #[default]
    Grbl,
    Marlin,
    /// Plottersprache mit 40 Schritten je Millimeter.
    Hpgl,
    Svg,
    Dxf,
}
impl Out {
    pub const ALL: [(Out, &'static str, &'static str); 5] = [(Out::Grbl, "GRBL", "nc"), (Out::Marlin, "Marlin", "gcode"), (Out::Hpgl, "HPGL", "plt"), (Out::Svg, "SVG", "svg"), (Out::Dxf, "DXF", "dxf")];
    pub fn ext(self) -> &'static str {
        Out::ALL.iter().find(|p| p.0 == self).map_or("nc", |p| p.2)
    }
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Beam {
    pub out: Out,
    /// Breite des Schnitts; die Hälfte davon wird ausgeglichen.
    pub kerf: f64,
    /// Leistung in Prozent und Geschwindigkeit in mm/min zum Schneiden.
    pub power: f64,
    pub speed: f64,
    pub passes: u32,
    /// Dasselbe für Linien, die nur angeritzt werden.
    pub mark_power: f64,
    pub mark_speed: f64,
    /// Bilder: Zeilenabstand, größte Leistung, Geschwindigkeit.
    pub pitch: f64,
    pub image_power: f64,
    pub image_speed: f64,
    /// Einstechen im Abfall, so weit vom Rand entfernt.
    pub lead: f64,
    /// Schleppmesser: Abstand der Klinge von der Drehachse.
    pub knife: f64,
    /// Über den Anfang hinaus weiterschneiden.
    pub over: f64,
    /// Zahl für volle Leistung.
    pub full: f64,
    pub air: bool,
}
impl Default for Beam {
    fn default() -> Self {
        Beam { out: Out::Grbl, kerf: 0.15, power: 80.0, speed: 600.0, passes: 1, mark_power: 20.0, mark_speed: 2000.0, pitch: 0.1, image_power: 40.0, image_speed: 3000.0, lead: 0.0, knife: 0.0, over: 0.0, full: 1000.0, air: true }
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct Stroke {
    pub pts: Vec<V2>,
    pub mark: bool,
}
impl Stroke {
    pub fn length(&self) -> f64 {
        self.pts.windows(2).map(|w| dist2(w[0], w[1])).sum()
    }
}
/// Graustufenbild auf dem Werkstück; 0 bleibt leer, 255 brennt am stärksten. Zeile 0 liegt oben.
#[derive(Clone, Debug, Default)]
pub struct Picture {
    pub at: V2,
    pub size: V2,
    pub w: usize,
    pub h: usize,
    pub ink: Vec<u8>,
}
#[derive(Clone, Debug, Default)]
pub struct Route {
    /// In der Reihenfolge, in der gearbeitet wird; das Bild kommt davor.
    pub strokes: Vec<Stroke>,
    pub image: Option<Picture>,
}
/// Ordnet offene und geschlossene Linien: Gravur zuerst, dann innere Ränder vor äußeren, immer zur nächsten.
pub fn plan(cut: &Area, marks: &[Vec<V2>], image: Option<Picture>, b: &Beam) -> Route {
    let mut out = Route { image, ..Default::default() };
    let mut at = [0.0; 2];
    let mut left: Vec<Vec<V2>> = marks.iter().filter(|m| m.len() > 1).cloned().collect();
    while !left.is_empty() {
        let ends = |m: &Vec<V2>| dist2(m[0], at).min(dist2(m[m.len() - 1], at));
        let i = (0..left.len()).min_by(|x, y| ends(&left[*x]).total_cmp(&ends(&left[*y]))).unwrap_or(0);
        let mut m = left.swap_remove(i);
        if dist2(m[m.len() - 1], at) < dist2(m[0], at) {
            m.reverse();
        }
        at = m[m.len() - 1];
        out.strokes.push(Stroke { pts: m, mark: true });
    }
    let loops = if b.kerf.abs() > 1e-9 { cut.sharp(b.kerf / 2.0) } else { cut.clone() }.loops();
    // Wie viele Ränder liegen um jeden herum?
    let deep: Vec<usize> = loops.iter().enumerate().map(|(i, l)| loops.iter().enumerate().filter(|(j, o)| *j != i && inside(o, l[0]) && area2(o).abs() > area2(l).abs()).count()).collect();
    let mut left: Vec<(usize, usize)> = deep.into_iter().enumerate().collect();
    // Ein Rand ist erst dran, wenn alles in ihm geschnitten ist.
    while !left.is_empty() {
        let ready = |i: usize| !left.iter().any(|(j, _)| *j != i && inside(&loops[i], loops[*j][0]) && area2(&loops[*j]).abs() < area2(&loops[i]).abs());
        let near = |i: usize| loops[i].iter().map(|p| dist2(*p, at)).fold(f64::INFINITY, f64::min);
        let Some(k) = (0..left.len()).filter(|k| ready(left[*k].0)).min_by(|x, y| near(left[*x].0).total_cmp(&near(left[*y].0))) else { break };
        let (i, _) = left.swap_remove(k);
        let mut l = loops[i].clone();
        start_near(&mut l, at);
        let hole = area2(&l) < 0.0;
        let first = l[0];
        let mut p = vec![];
        if b.lead > 0.0 {
            // Anfahren von der Seite, die Abfall wird; passt es dort nicht, direkt auf der Linie.
            let d = unit2(sub2(l[1], l[0]));
            let q = add2(lerp2(l[0], l[1], 0.5), mul2(perp(d), -b.lead));
            let m = lerp2(l[0], l[1], 0.5);
            let free = if hole { inside(&l, q) } else { !loops.iter().any(|o| inside(o, q)) };
            if free {
                l.rotate_left(1);
                l.push(m);
                l.rotate_right(1);
                p.push(q);
            }
        }
        let start = l[0];
        p.extend(&l);
        p.push(start);
        let mut rest = b.over;
        for q in l.iter().cycle().skip(1).take(l.len()) {
            if rest <= 1e-9 {
                break;
            }
            let last = p[p.len() - 1];
            let d = dist2(last, *q);
            p.push(if d > rest { lerp2(last, *q, rest / d) } else { *q });
            rest -= d;
        }
        if b.knife > 0.0 {
            p = drag(&p, b.knife);
        }
        at = first;
        out.strokes.push(Stroke { pts: p, mark: false });
    }
    out
}
/// Führt die Drehachse eines Schleppmessers so, dass die Klinge der Linie folgt.
fn drag(p: &[V2], r: f64) -> Vec<V2> {
    let mut o: Vec<V2> = vec![p[0]];
    let mut last: Option<f64> = None;
    for w in p.windows(2).filter(|w| dist2(w[0], w[1]) > 1e-9) {
        let a = angle2(sub2(w[1], w[0]));
        if let Some(b) = last {
            // Um die Ecke schwenken, während die Klinge stehen bleibt.
            let mut t = (a - b).rem_euclid(TAU);
            if t > PI {
                t -= TAU;
            }
            let n = (t.abs() / 0.2).ceil() as usize;
            o.extend((1..n).map(|i| polar(w[0], r, b + t * i as f64 / n as f64)));
        }
        o.push(polar(w[0], r, a));
        o.push(polar(w[1], r, a));
        last = Some(a);
    }
    o
}
/// Eine Zeile des Bildes: Anfang, Ende und Leistung je Stück.
type Line = Vec<(V2, V2, u8)>;
impl Picture {
    /// Zeilen von oben nach unten, abwechselnd hin und her. Gleiche Werte bilden ein Stück.
    fn lines(&self, pitch: f64) -> Vec<Line> {
        let n = (self.size[1] / pitch.max(0.01)).round().max(1.0) as usize;
        let mut out = vec![];
        if self.w == 0 || self.h == 0 || self.ink.len() < self.w * self.h {
            return out;
        }
        for i in 0..n {
            let row = ((i as f64 + 0.5) / n as f64 * self.h as f64) as usize;
            let row = &self.ink[row.min(self.h - 1) * self.w..][..self.w];
            let y = self.at[1] + self.size[1] * (1.0 - (i as f64 + 0.5) / n as f64);
            let x = |k: usize| self.at[0] + self.size[0] * k as f64 / self.w as f64;
            let mut line: Line = vec![];
            let mut k = 0;
            while k < self.w {
                let j = (k..self.w).find(|j| row[*j] != row[k]).unwrap_or(self.w);
                line.push(([x(k), y], [x(j), y], row[k]));
                k = j;
            }
            while line.first().is_some_and(|l| l.2 == 0) {
                line.remove(0);
            }
            while line.last().is_some_and(|l| l.2 == 0) {
                line.pop();
            }
            if line.is_empty() {
                continue;
            }
            if out.len() % 2 == 1 {
                line.reverse();
                line.iter_mut().for_each(|l| std::mem::swap(&mut l.0, &mut l.1));
            }
            out.push(line);
        }
        out
    }
}
impl Route {
    pub fn minutes(&self, b: &Beam) -> f64 {
        let cut: f64 = self.strokes.iter().map(|s| s.length() / if s.mark { b.mark_speed } else { b.speed / f64::from(b.passes.max(1)) }.max(1.0)).sum();
        let way: f64 = self.strokes.windows(2).map(|w| dist2(w[0].pts[w[0].pts.len() - 1], w[1].pts[0]) / 6000.0).sum();
        let image: f64 = self.image.iter().flat_map(|i| i.lines(b.pitch)).map(|l| dist2(l[0].0, l[l.len() - 1].1) / b.image_speed.max(1.0)).sum();
        cut + way + image
    }
    pub fn write(&self, b: &Beam, title: &str) -> String {
        match b.out {
            Out::Grbl | Out::Marlin => self.gcode(b, title),
            Out::Hpgl => self.hpgl(b),
            Out::Svg => self.svg(),
            Out::Dxf => {
                // Schnitte als geschlossene Linien, Ritzlinien als eigene Ebene.
                let mut d = Drawing::default();
                for s in &self.strokes {
                    if s.mark {
                        d.bends.extend(s.pts.windows(2).map(|w| crate::metal::Bend { a: w[0], b: w[1], angle: 0.0, r: 0.0, up: true, width: 0.0 }));
                    } else {
                        let mut p = s.pts.clone();
                        p.dedup_by(|a, b| dist2(*a, *b) < 1e-9);
                        if p.len() > 1 && dist2(p[0], p[p.len() - 1]) < 1e-9 {
                            p.pop();
                        }
                        d.cut.push(crate::make::Loop::polygon(p));
                    }
                }
                d.dxf().replace("BEND_UP", "MARK")
            }
        }
    }
    fn gcode(&self, b: &Beam, title: &str) -> String {
        let mut w = Writer::default();
        let marlin = b.out == Out::Marlin;
        w.line(&format!("; {} - PixelFlop", plain(title)));
        w.line("G21");
        w.line("G90");
        if b.air {
            w.line("M8");
        }
        let s = |p: f64| num(p.clamp(0.0, 100.0) / 100.0 * b.full, 0);
        // M4 passt die Leistung beim Bremsen an; Einbrennungen an den Ecken bleiben aus.
        let on = if marlin { "M3" } else { "M4" };
        if let Some(i) = &self.image {
            w.line(&format!("{on} S0"));
            for l in i.lines(b.pitch) {
                // Anlauf vor der Zeile, damit die Geschwindigkeit stimmt.
                let d = if l[0].1[0] > l[0].0[0] { 2.0 } else { -2.0 };
                let (a, z) = (l[0].0, l[l.len() - 1].1);
                w.go("G0", [Some(a[0] - d), Some(a[1]), None], " S0", None);
                w.go("G1", [Some(a[0]), None, None], " S0", Some(b.image_speed));
                for (_, q, v) in &l {
                    w.go("G1", [Some(q[0]), None, None], &format!(" S{}", s(b.image_power * f64::from(*v) / 255.0)), Some(b.image_speed));
                }
                w.go("G1", [Some(z[0] + d), None, None], " S0", Some(b.image_speed));
            }
            w.line("M5");
            w.forget();
        }
        for k in &self.strokes {
            let (p, f, n) = if k.mark { (b.mark_power, b.mark_speed, 1) } else { (b.power, b.speed, b.passes.max(1)) };
            let line: Vec<V3> = k.pts.iter().map(|p| [p[0], p[1], 0.0]).collect();
            for _ in 0..n {
                w.go("G0", [Some(line[0][0]), Some(line[0][1]), None], "", marlin.then_some(6000.0));
                w.line(&format!("{on} S{}", s(p)));
                w.run(&line, f, true);
                w.line("M5");
            }
        }
        if b.air {
            w.line("M9");
        }
        w.line("G0 X0 Y0");
        w.line(if marlin { "M84" } else { "M2" });
        w.out
    }
    fn hpgl(&self, b: &Beam) -> String {
        let mut o = String::from("IN;PA;");
        let q = |p: V2| format!("{},{}", (p[0] * 40.0).round(), (p[1] * 40.0).round());
        let mut pen = 0;
        for s in &self.strokes {
            // Stift 1 schneidet, Stift 2 ritzt.
            let n = if s.mark { 2 } else { 1 };
            if n != pen {
                pen = n;
                _ = write!(o, "SP{n};VS{};", num((if s.mark { b.mark_speed } else { b.speed } / 600.0).max(1.0), 0));
            }
            for _ in 0..if s.mark { 1 } else { b.passes.max(1) } {
                _ = write!(o, "PU{};PD{};", q(s.pts[0]), s.pts[1..].iter().map(|p| q(*p)).collect::<Vec<_>>().join(","));
            }
        }
        o.push_str("PU0,0;SP0;\n");
        o
    }
    fn svg(&self) -> String {
        let mut k = Bounds::of(self.strokes.iter().flat_map(|s| &s.pts).map(|p| [p[0], p[1], 0.0]));
        if k.is_empty() {
            k = Bounds::of([[0.0; 3]]);
        }
        let (w, h) = (k.size()[0] + 2.0, k.size()[1] + 2.0);
        let mut o = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w:.3}mm\" height=\"{h:.3}mm\" viewBox=\"0 0 {w:.3} {h:.3}\" fill=\"none\" stroke-width=\"0.05\">\n");
        for s in &self.strokes {
            _ = write!(o, "<path stroke=\"{}\" d=\"", if s.mark { "#0000ff" } else { "#ff0000" });
            s.pts.iter().enumerate().for_each(|(i, p)| _ = write!(o, "{}{:.4} {:.4}", if i == 0 { "M" } else { "L" }, p[0] - k.min[0] + 1.0, k.max[1] - p[1] + 1.0));
            o.push_str("\"/>\n");
        }
        o.push_str("</svg>\n");
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inner_cuts_come_first_and_sizes_hold() {
        let ring = |x: f64| Area::rect([x, 0.0], [x + 30.0, 30.0]).minus(&Area::circle([x + 15.0, 15.0], 10.0)).or(&Area::circle([x + 15.0, 15.0], 4.0));
        let a = ring(0.0).or(&ring(40.0));
        let mark = vec![vec![[2.0, 2.0], [6.0, 2.0]]];
        let b = Beam { kerf: 0.2, lead: 1.0, ..Default::default() };
        let r = plan(&a, &mark, None, &b);
        assert_eq!(r.strokes.len(), 7);
        assert!(r.strokes[0].mark);
        // Außen kommt erst nach allem, was darin liegt.
        let size = |s: &Stroke| { let b = Bounds::of(s.pts[1..].iter().map(|p| [p[0], p[1], 0.0])); (b.center()[0] < 35.0, b.size()[0]) };
        for left in [true, false] {
            let s: Vec<f64> = r.strokes[1..].iter().map(size).filter(|s| s.0 == left).map(|s| s.1).collect();
            assert!((s[0] - 8.2).abs() < 0.05 && (s[1] - 19.8).abs() < 0.05 && (s[2] - 30.2).abs() < 0.05, "{s:?}");
        }
        for out in Out::ALL {
            let t = r.write(&Beam { out: out.0, ..b.clone() }, "Ringe");
            assert!(t.is_ascii() && t.len() > 300, "{}", out.1);
        }
        let g = r.write(&b, "Ringe");
        assert!(g.contains("G3") || g.contains("G2"));
        assert_eq!(g.matches("M4 S").count(), g.matches("M5").count());
    }
    #[test]
    fn a_picture_burns_only_where_it_is_dark() {
        let i = Picture { at: [10.0, 5.0], size: [4.0, 2.0], w: 4, h: 2, ink: vec![0, 255, 255, 0, 0, 0, 0, 128] };
        let l = i.lines(1.0);
        assert_eq!(l, [vec![([11.0, 6.5], [13.0, 6.5], 255)], vec![([14.0, 5.5], [13.0, 5.5], 128)]]);
        let g = plan(&Area::default(), &[], Some(i), &Beam { pitch: 1.0, ..Default::default() }).write(&Beam { pitch: 1.0, ..Default::default() }, "");
        assert!(g.contains("X13 S400") && g.contains("S201") && !g.contains("NaN"));
    }
    #[test]
    fn a_dragged_blade_stays_on_the_line() {
        let p = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]];
        let d = drag(&p, 0.5);
        // Die Klinge hängt eine Länge hinter der Achse.
        let mut k = p[0];
        for q in &d[1..] {
            let v = sub2(*q, k);
            if len2(v) > 0.5 {
                k = sub2(*q, mul2(unit2(v), 0.5));
            }
            assert!(k[1].abs() < 0.01 || (k[0] - 10.0).abs() < 0.01, "{k:?}");
        }
        assert!(dist2(k, [10.0, 10.0]) < 0.01);
    }
}
