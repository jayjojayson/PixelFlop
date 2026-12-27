//! Baut aus fremden Formaten denselben Aufbau, den auch STEP-Dateien haben. Vernetzen und Zusammensetzen läuft dadurch
//! für alle Austauschformate gleich.

use super::curve::Curve;
use super::parse::Val;
use super::read::{File, Mesher};
use super::skin::Skin;
use crate::Error;
use crate::math::*;
use crate::solid::Solid;
use std::collections::HashMap;

pub struct Build {
    f: File,
    next: u32,
    /// Ecken und Kanten näher als das sind dieselben.
    tol: f64,
    cells: HashMap<[i64; 3], Vec<(u32, V3)>>,
    lines: HashMap<(u32, u32), Vec<(u32, Curve, [V3; 2])>>,
}
impl Build {
    pub fn new(tol: f64) -> Build {
        Build { f: File::default(), next: 1, tol: tol.max(1e-9), cells: HashMap::new(), lines: HashMap::new() }
    }
    fn put(&mut self, n: &str, a: Vec<Val>) -> u32 {
        self.next += 1;
        self.f.e.insert(self.next, vec![(n.into(), a)]);
        self.next
    }
    pub fn corner(&mut self, p: V3) -> u32 {
        let v = p.iter().map(|v| Val::Num(*v)).collect();
        let c = self.put("CARTESIAN_POINT", vec![Val::None, Val::List(v)]);
        self.put("VERTEX_POINT", vec![Val::None, Val::Ref(c)])
    }
    /// Ecke an dieser Stelle; eine schon vorhandene in der Nähe wird genommen.
    pub fn near(&mut self, p: V3) -> u32 {
        let c = p.map(|v| (v / (self.tol * 2.0)).floor() as i64);
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    if let Some(v) = self.cells.get(&[c[0] + x, c[1] + y, c[2] + z]).and_then(|l| l.iter().find(|v| dist(v.1, p) < self.tol)) {
                        return v.0;
                    }
                }
            }
        }
        let i = self.corner(p);
        self.cells.entry(c).or_default().push((i, p));
        i
    }
    pub fn edge(&mut self, c: Curve, a: u32, b: u32) -> u32 {
        self.next += 1;
        let i = self.next;
        self.f.curves.insert(i, c);
        self.put("EDGE_CURVE", vec![Val::None, Val::Ref(a), Val::Ref(b), Val::Ref(i), Val::Enum("T".into())])
    }
    /// Kante zwischen zwei Orten. Gibt es dort schon eine mit demselben Verlauf, wird sie benutzt; das zweite Ergebnis
    /// sagt, ob sie in dieselbe Richtung läuft.
    pub fn shared(&mut self, c: Curve, a: V3, b: V3) -> Option<(u32, bool)> {
        let (i, j) = (self.near(a), self.near(b));
        let mid = |c: &Curve, a: V3, b: V3, k: f64| {
            let (s, mut e) = (c.find(a), c.find(b));
            if let Some(w) = c.range().1 {
                if e <= s + 1e-9 * w {
                    e += w;
                }
                let [lo, hi] = c.range().0;
                let t = s + (e - s) * k;
                return c.at(if t > hi { t - (hi - lo) } else { t });
            }
            if i == j {
                let [lo, hi] = c.range().0;
                return c.at(lo + (hi - lo) * k);
            }
            c.at(s + (e - s) * k)
        };
        if i == j && matches!(c, Curve::Line { .. }) {
            return None;
        }
        let m = [0.3, 0.6].map(|k| mid(&c, a, b, k));
        if i == j && dist(m[0], a).max(dist(m[1], a)) < self.tol {
            return None;
        }
        // Beide Richtungen prüfen, der Verlauf darf anders beschrieben sein.
        let slack = self.tol * 3.0;
        let on = |d: &Curve, e: &[V3; 2]| m.iter().all(|q| {
            let t = d.find(*q);
            let hit = dist(d.at(t), *q) < slack;
            // Auf einem Kreis liegen beide Bögen zwischen zwei Punkten; nur einer ist gemeint.
            hit && (i == j || d.range().1.is_none() || {
                let (s, w) = (d.find(e[0]), d.range().1.unwrap_or(1.0));
                (t - s).rem_euclid(w) <= (d.find(e[1]) - s).rem_euclid(w) + 1e-6 * w
            })
        });
        let key = (i.min(j), i.max(j));
        if let Some((e, d, _)) = self.lines.get(&key).and_then(|l| l.iter().find(|l| on(&l.1, &l.2))) {
            let same = if i == j {
                let (x, y) = (d.find(m[0]), d.find(m[1]));
                let w = d.range().1.unwrap_or(1.0);
                (y - x).rem_euclid(w) < w / 2.0
            } else {
                self.f.e[e][0].1[1] == Val::Ref(i)
            };
            return Some((*e, same));
        }
        let e = self.edge(c.clone(), i, j);
        self.lines.entry(key).or_default().push((e, c, [a, b]));
        Some((e, true))
    }
    /// Bringt Kanten in die Reihenfolge, in der sie aneinanderstoßen.
    pub fn ordered(&self, l: Vec<(u32, bool)>) -> Vec<(u32, bool)> {
        let ends = |(e, way): (u32, bool)| {
            let a = &self.f.e[&e][0].1;
            let (a, b) = (a[1].id(), a[2].id());
            if way { (a, b) } else { (b, a) }
        };
        let mut left = l;
        let mut out: Vec<(u32, bool)> = vec![];
        while !left.is_empty() {
            let i = out.last().map(|l| ends(*l).1).and_then(|p| left.iter().position(|e| ends(*e).0 == p)).unwrap_or(0);
            out.push(left.remove(i));
        }
        out
    }
    /// Fläche mit ihren Rändern. `same` sagt, ob ihre Außenseite dorthin zeigt, wohin die Trägerfläche zeigt.
    pub fn face(&mut self, s: Option<Skin>, loops: Vec<Vec<(u32, bool)>>, same: bool) -> u32 {
        let flag = |b: bool| Val::Enum(if b { "T" } else { "F" }.into());
        let mut bounds = vec![];
        for l in loops {
            let v = l.into_iter().map(|(e, way)| Val::Ref(self.put("ORIENTED_EDGE", vec![Val::None, Val::None, Val::None, Val::Ref(e), flag(way)]))).collect();
            let l = self.put("EDGE_LOOP", vec![Val::None, Val::List(v)]);
            bounds.push(Val::Ref(self.put("FACE_BOUND", vec![Val::None, Val::Ref(l), flag(true)])));
        }
        self.next += 1;
        let i = self.next;
        let known = s.is_some();
        self.f.skins.extend(s.map(|s| (i, s)));
        // Eine unbekannte Trägerfläche verweist ins Leere und wird aus dem Rand geschätzt.
        self.put("ADVANCED_FACE", vec![Val::None, Val::List(bounds), Val::Ref(i), flag(same || !known)])
    }
    fn mesher(&self, k: f64, feat: u32) -> Mesher<'_> {
        Mesher::new(&self.f, feat, 1.0, 0.01 / k)
    }
    /// Körper aus geschlossenen Hüllen; die erste liegt außen. Flächen stehen mit `true` andersherum.
    pub fn solid(&self, shells: &[Vec<(u32, bool)>], k: f64, feat: u32) -> Result<(Solid, bool), Error> {
        let mut m = self.mesher(k, feat);
        for (i, s) in shells.iter().enumerate() {
            m.hull(i > 0, |m| m.faces(s));
        }
        m.done(k, false)
    }
    /// Lose Flächen: Was aneinanderhängt, wird ein Stück, ringsum geschlossen ein Körper. Dazu die erste Fläche jedes Stücks.
    pub fn loose(&self, faces: &[(u32, bool)], k: f64, feat: u32) -> Vec<(usize, Solid, bool)> {
        let mut m = self.mesher(k, feat);
        let mut of = vec![];
        for (i, f) in faces.iter().enumerate() {
            let n = m.count();
            m.faces(std::slice::from_ref(f));
            of.extend((n..m.count()).map(|_| i));
        }
        m.pieces().into_iter().filter_map(|(f, m)| m.done(k, true).ok().map(|(s, bad)| (of[f], s, bad))).collect()
    }
}
