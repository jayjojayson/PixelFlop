//! Programme für Fräsen, Laser und Schneidplotter: Zahlen, Bögen und Kopf der einzelnen Steuerungen.

use crate::cam::{Go, Job, Kind, Plan, Post};
use crate::math::*;
use std::fmt::Write;

/// Zahl mit höchstens `n` Stellen und Punkt, ohne überflüssige Nullen.
pub fn num(v: f64, n: usize) -> String {
    let s = format!("{v:.n$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s == "-0" { "0".into() } else { s.into() }
}
/// Kommentare vertragen Steuerungen nur ohne Umlaute und Klammern.
pub fn plain(s: &str) -> String {
    s.chars()
        .flat_map(|c| match c {
            'ä' => "ae".chars().collect(),
            'ö' => "oe".chars().collect(),
            'ü' => "ue".chars().collect(),
            'Ä' => "Ae".chars().collect(),
            'Ö' => "Oe".chars().collect(),
            'Ü' => "Ue".chars().collect(),
            'ß' => "ss".chars().collect(),
            '(' | ')' | ';' | '%' => vec!['-'],
            c if c.is_ascii() && !c.is_control() => vec![c],
            _ => vec!['_'],
        })
        .collect()
}

/// Stück einer Bahn: gerade oder im Bogen um `c`, `left` gegen den Uhrzeiger.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Bit {
    Line(V3),
    Arc { to: V3, c: V2, left: bool },
}
/// Fasst Punkte, die auf einem Kreis liegen, zu Bögen zusammen. Die Höhe muss sich dabei gleichmäßig ändern.
pub fn arcs(p: &[V3], tol: f64) -> Vec<Bit> {
    let xy = |p: V3| [p[0], p[1]];
    // Passt ein Kreis durch die Punkte i bis j?
    let fit = |i: usize, j: usize| -> Option<(V2, bool)> {
        let (a, m, b) = (xy(p[i]), xy(p[(i + j) / 2]), xy(p[j]));
        let (u, v) = (sub2(m, a), sub2(b, a));
        let k = 2.0 * cross2(u, v);
        if k.abs() < 1e-9 {
            return None;
        }
        let (uu, vv) = (dot2(u, u), dot2(v, v));
        let c = add2(a, [(v[1] * uu - u[1] * vv) / k, (u[0] * vv - v[0] * uu) / k]);
        let r = dist2(a, c);
        let left = k > 0.0;
        if !(0.05..2000.0).contains(&r) {
            return None;
        }
        let ang = |q: V2| angle2(sub2(q, c));
        let turn = |x: V2, y: V2| { let w = (ang(y) - ang(x)).rem_euclid(TAU); if left { w } else { (TAU - w).rem_euclid(TAU) } };
        let mut sum = 0.0;
        let steps: Vec<f64> = (i..j).map(|n| turn(xy(p[n]), xy(p[n + 1]))).collect();
        let all: f64 = steps.iter().sum();
        // Über den Halbkreis hinaus werden Mittelpunkte ungenau.
        if all > PI * 0.98 || all < 1e-6 {
            return None;
        }
        for (n, w) in steps.iter().enumerate() {
            let q = p[i + n + 1];
            sum += w;
            let sag = r * (1.0 - (w / 2.0).cos());
            if *w > 0.6 || sag > tol * 3.0 || (dist2(xy(q), c) - r).abs() > tol || (p[i][2] + (p[j][2] - p[i][2]) * sum / all - q[2]).abs() > tol {
                return None;
            }
        }
        Some((c, left))
    };
    let mut out = vec![];
    let mut i = 0;
    while i + 1 < p.len() {
        let mut best = None;
        if i + 3 < p.len() && fit(i, i + 3).is_some() {
            // Erst verdoppeln, dann eingrenzen.
            let (mut lo, mut step) = (i + 3, 4);
            while lo + step < p.len() && fit(i, lo + step).is_some() {
                lo += step;
                step *= 2;
            }
            while step > 0 {
                if lo + step < p.len() && fit(i, lo + step).is_some() {
                    lo += step;
                }
                step /= 2;
            }
            best = fit(i, lo).map(|f| (lo, f));
        }
        match best {
            Some((j, (c, left))) => {
                out.push(Bit::Arc { to: p[j], c, left });
                i = j;
            }
            None => {
                out.push(Bit::Line(p[i + 1]));
                i += 1;
            }
        }
    }
    out
}

/// Schreibt nur, was sich seit der letzten Zeile geändert hat.
#[derive(Default)]
pub struct Writer {
    pub out: String,
    at: [Option<String>; 3],
    feed: Option<String>,
    word: Option<&'static str>,
}
impl Writer {
    pub fn line(&mut self, s: &str) {
        self.out.push_str(s);
        self.out.push('\n');
    }
    /// Nach fremden Zeilen gilt nichts mehr als gesetzt.
    pub fn forget(&mut self) {
        (self.at, self.feed, self.word) = Default::default();
    }
    pub fn go(&mut self, word: &'static str, to: [Option<f64>; 3], extra: &str, feed: Option<f64>) {
        let mut s = String::new();
        for (i, v) in to.iter().enumerate() {
            let Some(v) = v else { continue };
            let t = num(*v, 3);
            if self.at[i].as_ref() != Some(&t) || (!extra.is_empty() && i < 2) {
                _ = write!(s, " {}{t}", ["X", "Y", "Z"][i]);
                self.at[i] = Some(t);
            }
        }
        if s.is_empty() && extra.is_empty() {
            return;
        }
        s += extra;
        if let Some(f) = feed.map(|f| num(f, 0)).filter(|f| self.feed.as_ref() != Some(f)) {
            _ = write!(s, " F{f}");
            self.feed = Some(f);
        }
        if self.word == Some(word) {
            self.line(s.trim_start());
        } else {
            self.word = Some(word);
            self.line(&format!("{word}{s}"));
        }
    }
    /// Zusammenhängende Schnittpunkte, wo es geht als Bögen.
    pub fn run(&mut self, p: &[V3], feed: f64, flat: bool) {
        let z = |p: V3| if flat { None } else { Some(p[2]) };
        let mut at = p[0];
        for b in arcs(p, 0.004) {
            match b {
                Bit::Line(q) => {
                    self.go("G1", [Some(q[0]), Some(q[1]), z(q)], "", Some(feed));
                    at = q;
                }
                Bit::Arc { to, c, left } => {
                    let ij = format!(" I{} J{}", num(c[0] - at[0], 4), num(c[1] - at[1], 4));
                    self.go(if left { "G3" } else { "G2" }, [Some(to[0]), Some(to[1]), z(to)], &ij, Some(feed));
                    at = to;
                }
            }
        }
    }
}

/// Programm für eine Fräse. `names` liefert die Bezeichnung jedes Arbeitsgangs für die Kommentare.
pub fn mill(job: &Job, plan: &Plan, title: &str, names: &dyn Fn(usize) -> String) -> String {
    let mut w = Writer::default();
    let note = |s: &str| if job.post == Post::Marlin { format!("; {}", plain(s)) } else { format!("({})", plain(s)) };
    if job.post == Post::Iso {
        w.line("%");
        w.line("O1000");
    }
    w.line(&note(&format!("{title} - PixelFlop")));
    let s = plan.stock.size();
    w.line(&note(&format!("Rohteil {} x {} x {} mm", num(s[0], 2), num(s[1], 2), num(s[2], 2))));
    let mut seen: Vec<u32> = vec![];
    for p in &plan.paths {
        if !seen.contains(&p.tool.num) {
            seen.push(p.tool.num);
            w.line(&note(&format!("T{} {} D{}", p.tool.num, match p.tool.kind { Kind::Flat => "Schaftfraeser", Kind::Ball => "Kugelfraeser", Kind::Vee => "Stichel", Kind::Drill => "Bohrer" }, num(p.tool.d, 3))));
        }
    }
    w.line(match job.post {
        Post::Iso => "G90 G94 G17 G21 G40 G49 G80",
        Post::LinuxCnc => "G90 G94 G17 G21 G40 G49 G64 P0.01",
        Post::Grbl => "G90 G94 G17 G21",
        Post::Marlin => "G90\nG21",
    });
    if job.post == Post::Iso {
        w.line("G54");
    }
    let mut now = None;
    for p in &plan.paths {
        w.line(&note(&names(p.op)));
        let t = &p.tool;
        if now != Some(t.num) {
            match job.post {
                Post::Iso | Post::LinuxCnc => {
                    if now.is_some() {
                        w.line("M5");
                    }
                    w.line(&format!("T{} M6", t.num));
                    if job.post == Post::Iso {
                        w.line(&format!("G43 H{}", t.num));
                    } else {
                        w.line("G43");
                    }
                }
                Post::Grbl | Post::Marlin => {
                    // Ohne Wechsler von Hand tauschen, die Spindel steht dabei.
                    if now.is_some() {
                        w.line("M5");
                        w.line(&note(&format!("Werkzeug T{} einsetzen, Hoehe neu antasten", t.num)));
                        w.line("M0");
                    }
                }
            }
            w.line(&format!("{} S{}", "M3", num(t.rpm, 0)));
            w.line(if job.post == Post::Marlin { "G4 P2000" } else { "G4 P2" });
            if job.coolant && now.is_none() {
                w.line("M8");
            }
            now = Some(t.num);
            w.forget();
        }
        let m = &p.moves;
        let mut i = 0;
        while i < m.len() {
            let q = m[i].to;
            match m[i].go {
                Go::Rapid => {
                    let last = i.checked_sub(1).map(|k| m[k].to);
                    // Die erste Bewegung geht zuerst nach oben, dann zur Seite.
                    if last.is_none() {
                        w.go("G0", [None, None, Some(q[2])], "", None);
                    }
                    w.go("G0", [Some(q[0]), Some(q[1]), Some(q[2])], "", (job.post == Post::Marlin).then_some(3000.0));
                    i += 1;
                }
                Go::Plunge => {
                    w.go("G1", [Some(q[0]), Some(q[1]), Some(q[2])], "", Some(t.plunge));
                    i += 1;
                }
                Go::Cut => {
                    let j = (i..m.len()).find(|k| m[*k].go != Go::Cut).unwrap_or(m.len());
                    let mut run: Vec<V3> = i.checked_sub(1).map(|k| m[k].to).into_iter().collect();
                    run.extend(m[i..j].iter().map(|m| m.to));
                    if run.len() == 1 {
                        run.insert(0, run[0]);
                    }
                    w.run(&run, t.feed, false);
                    i = j;
                }
            }
        }
    }
    if job.coolant {
        w.line("M9");
    }
    w.line("M5");
    match job.post {
        Post::Iso => w.line("G91 G28 Z0\nG90\nM30\n%"),
        Post::Marlin => w.line("M84"),
        _ => w.line("M30"),
    }
    w.out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn circles_become_arcs() {
        let p: Vec<V3> = (0..=90).map(|i| { let q = polar([5.0, 3.0], 10.0, TAU * f64::from(i) / 90.0); [q[0], q[1], -1.0 - f64::from(i) / 90.0] }).collect();
        let a = arcs(&p, 0.004);
        assert!(a.len() <= 4 && a[..2].iter().all(|b| matches!(b, Bit::Arc { c, left: true, .. } if dist2(*c, [5.0, 3.0]) < 1e-3)), "{a:?}");
        let sq = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0], [0.0, 10.0, 0.0], [0.0, 0.0, 0.0]];
        assert!(arcs(&sq, 0.004).iter().all(|b| matches!(b, Bit::Line(_))));
        assert_eq!((num(-0.0001, 3), num(10.0, 3), num(100.0, 0), num(1.250, 3)), ("0".into(), "10".into(), "100".into(), "1.25".into()));
    }
}
