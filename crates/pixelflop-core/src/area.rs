//! Bereiche der Entwicklung: Verlauf, Kreis und Pinsel mit eigenen Reglern.
//!
//! Orte stehen als Anteil von Breite und Höhe, Längen als Anteil der langen Seite. So passt ein Bereich
//! auf die kleine Vorschau genauso wie auf das volle Bild und auf andere Fotos.

use crate::buffer::PixelBuf;
use crate::filters::per_px;
use crate::photo;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// So viele Regler der Entwicklung wirken auch örtlich; die übrigen gehören zum Objektiv.
pub const LOCAL: usize = 14;
/// Längste Seite, mit der Pinselstriche gerechnet werden.
const FINE: usize = 1280;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    /// Halbmesser
    pub size: f32,
    /// Weicher Anteil des Halbmessers, 0 bis 1
    pub soft: f32,
    /// Deckkraft, 0 bis 1
    pub flow: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub erase: bool,
    pub at: Vec<[f32; 2]>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Form {
    /// Bis `from` voll, danach weich auslaufend bis `to`
    Line { from: [f32; 2], to: [f32; 2] },
    /// Innen voll, am Rand auslaufend. `turn` in Grad.
    Round { mid: [f32; 2], size: [f32; 2], turn: f32, soft: f32 },
    Brush { strokes: Vec<Stroke> },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Area {
    /// Bleibt beim Übertragen gleich, damit spätere Änderungen auf allen Fotos denselben Bereich treffen.
    pub id: u32,
    pub on: bool,
    pub form: Form,
    pub invert: bool,
    /// Der Rand folgt den Kanten im Foto.
    pub edges: bool,
    /// Stärke von 0 bis 1
    pub amount: f32,
    /// Was zu den Reglern des ganzen Fotos dazukommt
    pub v: Vec<f32>,
}
impl Default for Area {
    fn default() -> Self {
        Area { id: 0, on: true, form: Form::Brush { strokes: vec![] }, invert: false, edges: false, amount: 1.0, v: vec![0.0; LOCAL] }
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Abstand eines Punkts zu einer Strecke, zum Quadrat.
fn apart(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (d, e) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let n = d[0] * d[0] + d[1] * d[1];
    let t = if n > 0.0 { ((e[0] * d[0] + e[1] * d[1]) / n).clamp(0.0, 1.0) } else { 0.0 };
    let (x, y) = (e[0] - d[0] * t, e[1] - d[1] * t);
    x * x + y * y
}
fn paint(m: &mut [f32], w: usize, h: usize, s: &Stroke) {
    let long = w.max(h) as f32;
    let r = (s.size * long).max(0.7);
    let at: Vec<[f32; 2]> = s.at.iter().map(|p| [p[0] * w as f32, p[1] * h as f32]).collect();
    let Some(first) = at.first() else { return };
    // Ein einzelner Punkt ist eine Strecke ohne Länge.
    let legs: Vec<[[f32; 2]; 2]> = if at.len() == 1 { vec![[*first; 2]] } else { at.windows(2).map(|p| [p[0], p[1]]).collect() };
    let inner = (1.0 - s.soft).min(1.0 - 1.2 / r).max(0.0);
    m.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let y = y as f32 + 0.5;
        let mut near = vec![];
        for l in &legs {
            let (lo, hi) = (l[0][1].min(l[1][1]) - r, l[0][1].max(l[1][1]) + r);
            if y < lo || y > hi {
                continue;
            }
            if near.is_empty() {
                near = vec![f32::MAX; w];
            }
            let (x0, x1) = ((l[0][0].min(l[1][0]) - r).max(0.0) as usize, ((l[0][0].max(l[1][0]) + r).ceil().max(0.0) as usize).min(w));
            for (x, n) in near.iter_mut().enumerate().take(x1).skip(x0) {
                *n = n.min(apart([x as f32 + 0.5, y], l[0], l[1]));
            }
        }
        for (m, n) in row.iter_mut().zip(&near).filter(|p| *p.1 < r * r) {
            let c = (1.0 - smooth(inner, 1.0, n.sqrt() / r)) * s.flow;
            *m = if s.erase { *m * (1.0 - c) } else { *m + (1.0 - *m) * c };
        }
    });
}

impl Area {
    pub fn new(form: Form) -> Area {
        use std::hash::{BuildHasher, Hasher};
        // Zufällig genug, um Bereiche verschiedener Fotos auseinanderzuhalten.
        let id = std::collections::hash_map::RandomState::new().build_hasher().finish() as u32 | 1;
        Area { id, form, ..Default::default() }
    }
    /// Ändert der Bereich etwas?
    pub fn works(&self) -> bool {
        self.on && self.amount > 0.0 && self.v.iter().any(|v| *v != 0.0)
    }
    /// Ort des Griffs, an dem der Bereich zu fassen ist.
    pub fn pin(&self) -> Option<[f32; 2]> {
        match &self.form {
            Form::Line { from, to } => Some([(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0]),
            Form::Round { mid, .. } => Some(*mid),
            Form::Brush { strokes } => strokes.iter().find_map(|s| s.at.get(s.at.len() / 2).copied()),
        }
    }
    /// Verschiebt den ganzen Bereich.
    pub fn shift(&mut self, d: [f32; 2]) {
        let go = |p: &mut [f32; 2]| *p = [p[0] + d[0], p[1] + d[1]];
        match &mut self.form {
            Form::Line { from, to } => [from, to].into_iter().for_each(go),
            Form::Round { mid, .. } => go(mid),
            Form::Brush { strokes } => strokes.iter_mut().flat_map(|s| &mut s.at).for_each(go),
        }
    }
    /// Bringt Werte aus einer fremden Datei in brauchbare Grenzen.
    pub fn tidy(mut self) -> Area {
        let ok = |v: &mut f32, a: f32, b: f32| *v = if v.is_finite() { v.clamp(a, b) } else { a.max(0.0) };
        self.v.resize(LOCAL, 0.0);
        self.v.iter_mut().for_each(|v| ok(v, -100.0, 100.0));
        ok(&mut self.amount, 0.0, 1.0);
        let place = |p: &mut [f32; 2]| p.iter_mut().for_each(|v| ok(v, -10.0, 10.0));
        match &mut self.form {
            Form::Line { from, to } => [from, to].into_iter().for_each(place),
            Form::Round { mid, size, turn, soft } => {
                place(mid);
                size.iter_mut().for_each(|v| ok(v, 1e-3, 10.0));
                ok(turn, -3600.0, 3600.0);
                ok(soft, 0.0, 1.0);
            }
            Form::Brush { strokes } => {
                for s in strokes {
                    ok(&mut s.size, 1e-4, 1.0);
                    ok(&mut s.soft, 0.0, 1.0);
                    ok(&mut s.flow, 0.0, 1.0);
                    s.at.iter_mut().for_each(place);
                }
            }
        }
        self
    }
    /// Wirkung je Bildpunkt von 0 bis 1. `light` ist die Helligkeit des Fotos, an deren Kanten sich der Rand hält.
    pub fn mask(&self, w: usize, h: usize, light: Option<&[f32]>) -> Vec<f32> {
        let (fw, fh, long) = (w as f32, h as f32, w.max(h) as f32);
        let each = |f: &(dyn Fn(f32, f32) -> f32 + Sync)| -> Vec<f32> { (0..w * h).into_par_iter().map(|i| f((i % w) as f32 + 0.5, (i / w) as f32 + 0.5)).collect() };
        let mut m = match &self.form {
            Form::Line { from, to } => {
                let (a, b) = ([from[0] * fw, from[1] * fh], [to[0] * fw, to[1] * fh]);
                let d = [b[0] - a[0], b[1] - a[1]];
                let n = (d[0] * d[0] + d[1] * d[1]).max(1e-3);
                each(&|x, y| 1.0 - smooth(0.0, 1.0, ((x - a[0]) * d[0] + (y - a[1]) * d[1]) / n))
            }
            Form::Round { mid, size, turn, soft } => {
                let (sin, cos) = turn.to_radians().sin_cos();
                let r = size.map(|s| (s * long).max(0.5));
                let inner = (1.0 - soft).min(1.0 - 1.2 / r[0].min(r[1]).max(1.3));
                each(&|x, y| {
                    let (x, y) = (x - mid[0] * fw, y - mid[1] * fh);
                    1.0 - smooth(inner, 1.0, ((x * cos + y * sin) / r[0]).hypot((y * cos - x * sin) / r[1]))
                })
            }
            Form::Brush { strokes } => {
                let k = (FINE as f32 / long).min(1.0);
                let (sw, sh) = (((fw * k).round() as usize).max(1), ((fh * k).round() as usize).max(1));
                let mut m = vec![0.0; sw * sh];
                strokes.iter().for_each(|s| paint(&mut m, sw, sh, s));
                if k == 1.0 { m } else { photo::stretch(&m, sw, sh, w, h) }
            }
        };
        if let Some(l) = light.filter(|l| self.edges && l.len() == m.len()) {
            // Zweimal, damit der Rand auch bei weicher Kante klar am Motiv liegt.
            let r = 1.0 / 30.0;
            for r in [r, r / 3.0] {
                m = photo::guided_fast(l, &m, w, h, r, 0.0008);
            }
            m.par_iter_mut().for_each(|m| *m = smooth(0.1, 0.9, *m));
        }
        if self.invert {
            m.par_iter_mut().for_each(|m| *m = 1.0 - *m);
        }
        m.par_iter_mut().for_each(|m| *m = m.clamp(0.0, 1.0) * self.amount);
        m
    }
}

/// Eine ganze Entwicklung: Regler für das Foto und seine Bereiche.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Stored", into = "Stored")]
pub struct Recipe {
    pub v: Vec<f32>,
    pub areas: Vec<Area>,
}
/// Ohne Bereiche bleibt es bei der reinen Zahlenreihe, die auch ältere Fassungen lesen.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Stored {
    Plain(Vec<f32>),
    Full { v: Vec<f32>, areas: Vec<Area> },
}
impl From<Stored> for Recipe {
    fn from(s: Stored) -> Self {
        match s {
            Stored::Plain(v) => v.into(),
            Stored::Full { v, areas } => Recipe { v, areas: areas.into_iter().map(Area::tidy).collect() },
        }
    }
}
impl From<Recipe> for Stored {
    fn from(r: Recipe) -> Self {
        if r.areas.is_empty() { Stored::Plain(r.v) } else { Stored::Full { v: r.v, areas: r.areas } }
    }
}
impl From<Vec<f32>> for Recipe {
    fn from(v: Vec<f32>) -> Self {
        Recipe { v, areas: vec![] }
    }
}
impl Recipe {
    /// Bleibt ein fertiges Bild damit, wie es ist?
    pub fn is_plain(&self) -> bool {
        self.areas.is_empty() && self.v.iter().all(|v| *v == 0.0)
    }
    pub fn area(&self, id: u32) -> Option<&Area> {
        self.areas.iter().find(|a| a.id == id)
    }
    /// Setzt einen Bereich an die Stelle seines Vorgängers oder hängt ihn an.
    pub fn put(&mut self, a: Area) {
        match self.areas.iter_mut().find(|b| b.id == a.id) {
            Some(b) => *b = a,
            None => self.areas.push(a),
        }
    }
    pub fn develop(&self, src: &PixelBuf) -> PixelBuf {
        photo::develop_areas(src, &self.v, &self.areas)
    }
    /// Entwickelt mit 8 Bit und färbt dabei einen Bereich rot ein.
    pub fn show(&self, src: &PixelBuf, id: Option<u32>) -> PixelBuf {
        let mut o = self.develop(src);
        o.set_depth(8);
        let Some(a) = id.and_then(|id| self.area(id)) else { return o };
        let light = a.edges.then(|| photo::light_of(src, &self.v));
        let m = Area { amount: 1.0, ..a.clone() }.mask(o.w as usize, o.h as usize, light.as_deref());
        let w = o.w as usize;
        per_px(&o, |x, y| {
            let (k, p) = (m[y as usize * w + x as usize] * 0.55, o.px(x, y));
            [p[0] + (235.0 - p[0]) * k, p[1] + (40.0 - p[1]) * k, p[2] + (50.0 - p[2]) * k, p[3]]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photo::{COUNT, EXPOSURE, develop};

    fn grey(w: u32, h: u32) -> PixelBuf {
        PixelBuf::filled(w, h, [100, 100, 100, 255])
    }
    fn brighter(form: Form) -> Area {
        let mut a = Area::new(form);
        a.v[EXPOSURE] = 1.0;
        a
    }
    fn dab(x: f32, y: f32, size: f32, erase: bool) -> Stroke {
        Stroke { size, soft: 0.3, flow: 1.0, erase, at: vec![[x, y]] }
    }
    #[test]
    fn each_form_works_only_where_it_lies() {
        let b = grey(120, 80);
        let mut all = vec![0.0; COUNT];
        all[EXPOSURE] = 1.0;
        let full = develop(&b, &all).get(60, 40)[0];
        let run = |a: &Area| Recipe { v: vec![0.0; COUNT], areas: vec![a.clone()] }.develop(&b);
        let line = run(&brighter(Form::Line { from: [0.5, 0.25], to: [0.5, 0.75] }));
        assert_eq!((line.get(60, 5)[0], line.get(60, 75)[0]), (full, 100));
        assert!((101..full).contains(&line.get(60, 40)[0]));
        let mut a = brighter(Form::Round { mid: [0.5, 0.5], size: [0.25, 0.1], turn: 0.0, soft: 0.5 });
        let o = run(&a);
        assert_eq!((o.get(60, 40)[0], o.get(80, 40)[0] > 100, o.get(60, 55)[0], o.get(5, 5)[0]), (full, true, 100, 100));
        // Um 90 Grad gedreht liegt die lange Seite senkrecht.
        a.form = Form::Round { mid: [0.5, 0.5], size: [0.25, 0.1], turn: 90.0, soft: 0.5 };
        let o = run(&a);
        assert!(o.get(80, 40)[0] == 100 && o.get(60, 55)[0] > 100);
        a.invert = true;
        assert_eq!((run(&a).get(60, 40)[0], run(&a).get(5, 5)[0]), (100, full));
        let mut a = brighter(Form::Brush { strokes: vec![Stroke { at: vec![[0.1, 0.5], [0.9, 0.5]], ..dab(0.0, 0.0, 0.08, false) }, dab(0.5, 0.5, 0.1, true)] });
        let o = run(&a);
        assert_eq!((o.get(20, 40)[0], o.get(60, 40)[0], o.get(60, 5)[0]), (full, 100, 100));
        a.on = false;
        assert_eq!(run(&a), b);
        (a.on, a.amount) = (true, 0.5);
        assert!((101..full).contains(&run(&a).get(20, 40)[0]));
    }
    #[test]
    fn a_full_area_equals_the_sliders_of_the_photo() {
        let mut b = PixelBuf::new(90, 60);
        (0..60).for_each(|y| (0..90).for_each(|x| b.set(x, y, [(x * 2) as u8 + 20, (y * 3) as u8 + 20, 90 + ((x * 7 + y * 3) % 13) as u8, 255])));
        let v = vec![30.0, -10.0, 0.4, 20.0, -50.0, 40.0, 10.0, -5.0, 30.0, 20.0, -30.0, 40.0, 0.0, 0.0];
        let mut all = v.clone();
        all.resize(COUNT, 0.0);
        // Ein umgekehrter Pinsel ohne Striche deckt alles.
        let a = Area { v, invert: true, ..Area::new(Form::Brush { strokes: vec![] }) };
        let (o, p) = (Recipe { v: vec![0.0; COUNT], areas: vec![a] }.develop(&b), develop(&b, &all));
        assert!(o.data.iter().zip(&p.data).all(|(a, b)| a.abs_diff(*b) < 2));
    }
    #[test]
    fn a_mask_is_the_same_at_every_size() {
        for f in [Form::Round { mid: [0.4, 0.6], size: [0.2, 0.3], turn: 20.0, soft: 0.6 }, Form::Brush { strokes: vec![dab(0.4, 0.6, 0.2, false)] }] {
            let a = Area::new(f);
            let (s, l) = (a.mask(200, 100, None), a.mask(3000, 1500, None));
            for (x, y) in [(80, 60), (60, 70), (110, 40), (10, 10)] {
                assert!((s[y * 200 + x] - l[(y * 15 + 7) * 3000 + x * 15 + 7]).abs() < 0.04, "{x} {y}");
            }
        }
    }
    #[test]
    fn edges_hold_the_border() {
        // Der Kreis ragt über die Kante bei x = 60 hinaus.
        let light: Vec<f32> = (0..120 * 80).map(|i| if i % 120 < 60 { 0.2 } else { 0.8 }).collect();
        let mut a = Area::new(Form::Round { mid: [0.38, 0.5], size: [0.22, 0.22], turn: 0.0, soft: 0.8 });
        let before = a.mask(120, 80, Some(&light));
        a.edges = true;
        let m = a.mask(120, 80, Some(&light));
        let jump = |m: &[f32]| m[40 * 120 + 58] - m[40 * 120 + 61];
        assert!(jump(&m) > jump(&before) + 0.15, "{} {}", jump(&before), jump(&m));
    }
    #[test]
    fn recipes_keep_the_old_format_and_repair_foreign_values() {
        let r: Recipe = serde_json::from_str("[1.0,2.5]").unwrap();
        assert_eq!((r.v.clone(), serde_json::to_string(&r).unwrap()), (vec![1.0, 2.5], "[1.0,2.5]".into()));
        let r = Recipe { areas: vec![brighter(Form::Line { from: [0.0, 0.0], to: [1.0, 0.3] })], ..r };
        assert_eq!(serde_json::from_str::<Recipe>(&serde_json::to_string(&r).unwrap()).unwrap(), r);
        let bad: Recipe = serde_json::from_str(r#"{"v":[],"areas":[{"amount":9,"v":[500],"form":{"Round":{"mid":[1e30,0],"size":[0,-3],"turn":0,"soft":7}}}]}"#).unwrap();
        assert_eq!((bad.areas[0].amount, bad.areas[0].v[0], bad.areas[0].v.len()), (1.0, 100.0, LOCAL));
        assert!(bad.areas[0].mask(20, 20, None).iter().all(|m| m.is_finite()));
    }
}
