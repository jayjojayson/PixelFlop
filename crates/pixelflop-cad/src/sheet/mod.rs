//! Technische Zeichnungen: Blätter mit Ansichten des Modells, Schnitten, Einzelheiten, Maßen und Zeichen.
//!
//! Maße des Papiers in Millimetern, gemessen von links unten. Alles hängt am Modell und zieht mit, wenn es sich ändert.

pub mod lines;
pub mod marks;
pub mod out;
pub mod page;
pub mod pick;

use crate::Error;
use crate::house::Sign;
use crate::make::{Loop, Region, prism};
use crate::math::*;
use crate::model::{Body, State};
use crate::refs::{BodyId, EdgeRef, FaceRef, PointRef};
use crate::solid::{Op, Solid, Surf, boolean, near_tri};
use lines::{Stroke, join};
pub use marks::{Auto, Geo, Mark, Rough, Seam, Style, Text, Tol, Way, What, marks_auto};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Schrittnummer der Flächen, die ein Schnitt erzeugt.
const KNIFE: u32 = u32::MAX;

#[derive(Clone, PartialEq, Debug)]
pub enum Path {
    Poly(Vec<V2>),
    /// Anfangswinkel und überstrichener Winkel, gegen den Uhrzeigersinn positiv.
    Arc { c: V2, r: f64, a: f64, w: f64 },
}
impl Path {
    pub fn line(a: V2, b: V2) -> Path {
        Path::Poly(vec![a, b])
    }
    pub fn circle(c: V2, r: f64) -> Path {
        Path::Arc { c, r, a: 0.0, w: TAU }
    }
    pub fn rect(a: V2, b: V2) -> Path {
        Path::Poly(vec![a, [b[0], a[1]], b, [a[0], b[1]], a])
    }
    pub fn full(&self) -> bool {
        matches!(self, Path::Arc { w, .. } if w.abs() > TAU - 1e-9)
    }
    pub fn len(&self) -> f64 {
        match self {
            Path::Poly(p) => p.windows(2).map(|w| dist2(w[0], w[1])).sum(),
            Path::Arc { r, w, .. } => r * w.abs(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0.0
    }
    /// Punkte mit höchstens `tol` Abweichung.
    pub fn points(&self, tol: f64) -> Vec<V2> {
        match *self {
            Path::Poly(ref p) => p.clone(),
            Path::Arc { c, r, a, w } => {
                let step = (1.0 - (tol / r.max(1e-9)).min(0.5)).acos() * 2.0;
                let n = ((w.abs() / step).ceil() as usize).clamp(2, 720);
                (0..=n).map(|i| polar(c, r, a + w * i as f64 / n as f64)).collect()
            }
        }
    }
    /// Vergrößert um `k` und verschoben.
    pub fn mapped(&self, k: f64, d: V2) -> Path {
        let m = |p: V2| add2(mul2(p, k), d);
        match self {
            Path::Poly(p) => Path::Poly(p.iter().map(|p| m(*p)).collect()),
            Path::Arc { c, r, a, w } => Path::Arc { c: m(*c), r: r * k, a: *a, w: *w },
        }
    }
    pub fn dist(&self, p: V2) -> f64 {
        if let Path::Arc { c, r, .. } = self {
            if self.full() {
                return (dist2(p, *c) - r).abs();
            }
        }
        self.points(0.05).windows(2).map(|w| seg_dist(w[0], w[1], p)).fold(f64::INFINITY, f64::min)
    }
}
pub fn seg_dist(a: V2, b: V2, p: V2) -> f64 {
    let d = sub2(b, a);
    let t = (dot2(sub2(p, a), d) / dot2(d, d).max(1e-300)).clamp(0.0, 1.0);
    dist2(p, lerp2(a, b, t))
}

/// Wie eine Linie gezeichnet wird. Die Breiten richten sich nach der breiten Linie des Blatts.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Pen {
    Seen,
    Hidden,
    Soft,
    Center,
    Hatch,
    /// Maße, Hinweislinien und Zeichen.
    Dim,
    /// Schnittverlauf an Enden und Knicken.
    Cut,
    Frame,
}
impl Pen {
    pub const ALL: [Pen; 8] = [Pen::Seen, Pen::Hidden, Pen::Soft, Pen::Center, Pen::Hatch, Pen::Dim, Pen::Cut, Pen::Frame];
    pub fn width(self, thick: f64) -> f64 {
        match self {
            Pen::Seen | Pen::Cut | Pen::Frame => thick,
            Pen::Hidden | Pen::Center | Pen::Dim => thick * 0.5,
            Pen::Soft | Pen::Hatch => thick * 0.36,
        }
    }
    /// Strich und Lücke im Wechsel, in Millimetern.
    pub fn dash(self, thick: f64) -> Vec<f64> {
        let d = thick * 0.5;
        match self {
            Pen::Hidden => vec![12.0 * d, 3.0 * d],
            Pen::Center => vec![24.0 * d, 3.0 * d, 1.0 * d, 3.0 * d],
            _ => vec![],
        }
    }
    /// Ebene in der DXF-Datei.
    pub fn layer(self) -> &'static str {
        match self {
            Pen::Seen => "VISIBLE",
            Pen::Hidden => "HIDDEN",
            Pen::Soft => "TANGENT",
            Pen::Center => "CENTER",
            Pen::Hatch => "HATCH",
            Pen::Dim => "DIMENSION",
            Pen::Cut => "SECTION",
            Pen::Frame => "FRAME",
        }
    }
}
/// Wozu etwas auf dem Blatt gehört.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Owner {
    Page,
    /// Schriftfeld und Stückliste.
    Block,
    Table,
    View(u32),
    Mark(u32),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Line(Path, Pen),
    Fill(Vec<V2>),
    /// Grundlinie bei `at`, `size` ist die Höhe eines Großbuchstabens, `align` -1 links, 0 mittig, 1 rechts.
    Text { at: V2, text: String, size: f64, angle: f64, align: i8, bold: bool },
}
#[derive(Clone, Debug, PartialEq)]
pub struct Ink {
    pub shape: Shape,
    pub of: Owner,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// Richtungen nach rechts und nach oben.
    Plain { x: V3, y: V3 },
    /// Grundriss: waagerechter Schnitt in dieser Höhe über dem tiefsten Punkt, von oben gesehen.
    Plan { h: f64 },
    /// Schnitt entlang einer Linie in einer anderen Ansicht; `flip` schaut zur anderen Seite.
    Section { of: u32, line: Vec<V2>, #[serde(default)] flip: bool },
    /// Vergrößerter Ausschnitt einer anderen Ansicht.
    Detail { of: u32, at: V2, r: f64 },
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct View {
    pub id: u32,
    pub look: Look,
    /// Mitte auf dem Papier.
    pub at: V2,
    /// Eigener Maßstab, sonst gilt der des Blatts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Bleibt mit einer anderen Ansicht in einer Flucht: Ansicht und Richtung (0 waagerechte, 1 senkrechte Lage gleich).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tie: Option<(u32, usize)>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub soft: bool,
    /// Buchstabe von Schnitt oder Einzelheit, sonst eine Beschriftung.
    #[serde(default)]
    pub label: String,
    /// Nur diese Körper; leer steht für alle sichtbaren.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only: Vec<BodyId>,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Border {
    /// Mit Feldern am Rand.
    #[default]
    Fields,
    Plain,
    None,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Block {
    #[default]
    Full,
    Small,
    None,
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Fields {
    pub title: String,
    pub number: String,
    pub company: String,
    pub author: String,
    pub checked: String,
    pub date: String,
    pub material: String,
    pub revision: String,
    /// Allgemeintoleranz, etwa ISO 2768-mK.
    pub general: String,
    pub surface: String,
}
/// Alles, was eine Vorlage ausmacht.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub paper: V2,
    pub scale: f64,
    /// Ansichten nach der europäischen Anordnung: Die Draufsicht liegt unten.
    pub first: bool,
    pub border: Border,
    pub block: Block,
    pub fields: Fields,
    /// Schrifthöhe der Maße.
    pub text: f64,
    pub digits: usize,
    /// Breite Linien; schmale sind halb so breit.
    pub line: f64,
}
impl Default for Setup {
    fn default() -> Self {
        Setup { paper: [420.0, 297.0], scale: 1.0, first: true, border: Border::Fields, block: Block::Full, fields: Fields { general: "ISO 2768-mK".into(), ..Default::default() }, text: 3.5, digits: 2, line: 0.5 }
    }
}
/// Blattgrößen, hochkant.
pub const PAPERS: [(&str, V2); 9] = [
    ("A4", [210.0, 297.0]),
    ("A3", [297.0, 420.0]),
    ("A2", [420.0, 594.0]),
    ("A1", [594.0, 841.0]),
    ("A0", [841.0, 1189.0]),
    ("Letter", [215.9, 279.4]),
    ("Legal", [215.9, 355.6]),
    ("Tabloid", [279.4, 431.8]),
    ("A5", [148.0, 210.0]),
];
/// Übliche Maßstäbe, von groß nach klein.
pub const SCALES: [f64; 15] = [100.0, 50.0, 20.0, 10.0, 5.0, 2.0, 1.0, 0.5, 0.2, 0.1, 0.05, 0.02, 0.01, 0.005, 0.002];
pub fn scale_name(k: f64) -> String {
    let n = |v: f64| crate::expr::show((v * 100.0).round() / 100.0);
    if k >= 1.0 { format!("{}:1", n(k)) } else { format!("1:{}", n(1.0 / k.max(1e-9))) }
}
impl Setup {
    pub fn paper_name(&self) -> String {
        let [w, h] = self.paper;
        let up = [w.min(h), w.max(h)];
        PAPERS.iter().find(|p| dist2(p.1, up) < 0.5).map_or_else(|| format!("{w:.0} × {h:.0}"), |p| p.0.into())
    }
    /// Zeichenfläche innerhalb des Rahmens: links unten und rechts oben.
    pub fn inner(&self) -> [V2; 2] {
        let [w, h] = self.paper;
        let small = w.min(h) < 200.0;
        match self.border {
            Border::None => [[5.0, 5.0], [w - 5.0, h - 5.0]],
            _ if small => [[10.0, 10.0], [w - 10.0, h - 10.0]],
            _ => [[20.0, 10.0], [w - 10.0, h - 10.0]],
        }
    }
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Sheet {
    pub id: u32,
    pub name: String,
    /// Punkt im Modell, der in jeder Ansicht in der Mitte liegt. Er bleibt stehen, wenn sich das Teil ändert, damit Schnitte an ihrer Stelle bleiben.
    #[serde(default)]
    pub center: V3,
    pub setup: Setup,
    #[serde(default)]
    pub views: Vec<View>,
    #[serde(default)]
    pub marks: Vec<Mark>,
    /// Stückliste zeigen.
    #[serde(default)]
    pub table: bool,
}

/// Was das Programm zum Blatt beisteuert.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub title: String,
    pub date: String,
    pub material: String,
    pub grams: f64,
    /// Nummer dieses Blatts und Anzahl aller.
    pub page: [usize; 2],
    pub parts: Vec<Item>,
    /// Türen und Räume, die ein Grundriss zeigt.
    pub signs: Vec<Sign>,
    /// Beschriftungen in der Sprache des Programms, siehe [`page::WORDS`].
    pub words: Vec<String>,
    pub comma: bool,
}
/// Zeile der Stückliste.
#[derive(Clone, Debug, Default)]
pub struct Item {
    pub name: String,
    pub count: usize,
    pub material: String,
    pub grams: f64,
    pub bodies: Vec<BodyId>,
}

/// Punkt in einer Ansicht, der am Modell hängt.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Spot {
    Point(PointRef),
    /// Äußerster Punkt einer Kante in eine Richtung der Ansicht.
    Rim(EdgeRef, V2),
    /// Stelle auf einer Kante, als Anteil ihrer Länge.
    On(EdgeRef, f64),
    /// Stelle auf einer Fläche.
    Face(FaceRef),
    /// Fest in der Ansicht, in Millimetern des Modells.
    Free(V2),
}

/// Was in einer Ansicht zu sehen ist, in Millimetern des Modells von ihrer Mitte aus.
pub struct Shown {
    pub frame: Frame,
    /// Körper, bei Schnitten schon geschnitten.
    pub state: State,
    pub strokes: Vec<Stroke>,
    /// Schnittflächen: Nummer des Körpers und Ränder.
    pub caps: Vec<(usize, Vec<Vec<V2>>)>,
    pub lo: V2,
    pub hi: V2,
}
impl Shown {
    pub fn spot(&self, s: &Spot) -> Result<V2, Error> {
        let flat = |p: V3| self.frame.to2(p);
        let edge = |e: &EdgeRef| -> Result<Vec<V3>, Error> {
            let (b, i) = self.state.edge(e)?;
            let s = &self.state.bodies[b].solid;
            Ok(s.edge_pts(&s.edges()[i]))
        };
        Ok(match s {
            Spot::Free(p) => *p,
            Spot::Point(p) => flat(self.state.point(p)?),
            Spot::Rim(e, d) => edge(e)?.into_iter().map(flat).max_by(|a, b| dot2(*a, *d).total_cmp(&dot2(*b, *d))).ok_or(Error::NoEdge)?,
            Spot::On(e, t) => {
                let p = edge(e)?;
                if let [a, b] = p[..] {
                    // Der Fußpunkt eines Abstands kann auch neben der Kante liegen.
                    return Ok(flat(lerp(a, b, *t)));
                }
                let mut rest = p.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>() * t.clamp(0.0, 1.0);
                for w in p.windows(2) {
                    let l = dist(w[0], w[1]);
                    if rest <= l {
                        return Ok(flat(lerp(w[0], w[1], rest / l.max(1e-12))));
                    }
                    rest -= l;
                }
                flat(*p.last().ok_or(Error::NoEdge)?)
            }
            Spot::Face(f) => {
                let (b, i) = self.state.face(f)?;
                let s = &self.state.bodies[b].solid;
                let near = (0..s.tris.len()).filter(|t| s.of[*t] == i).map(|t| near_tri(s.tri(t), f.at)).min_by(|a, b| dist(*a, f.at).total_cmp(&dist(*b, f.at)));
                flat(near.ok_or(Error::NoFace)?)
            }
        })
    }
    /// Körper, an dem ein Punkt hängt.
    pub fn body(&self, s: &Spot) -> Option<BodyId> {
        let b = match s {
            Spot::Face(f) => self.state.face(f).ok()?.0,
            Spot::On(e, _) | Spot::Rim(e, _) | Spot::Point(PointRef::Edge(e)) => self.state.edge(e).ok()?.0,
            Spot::Point(PointRef::Face(f)) => self.state.face(f).ok()?.0,
            Spot::Point(PointRef::Corner { body, .. }) => return Some(*body),
            _ => return None,
        };
        Some(self.state.bodies[b].id)
    }
    /// Gerade Kante in der Ansicht.
    pub fn line(&self, e: &EdgeRef) -> Result<[V2; 2], Error> {
        let (b, i) = self.state.edge(e)?;
        let s = &self.state.bodies[b].solid;
        let p = s.edge_pts(&s.edges()[i]);
        let (a, b) = (p[0], p[p.len() - 1]);
        if len(cross(sub(p[p.len() / 2], a), unit(sub(b, a)))) > 1e-4 || dist(a, b) < 1e-9 {
            return Err(Error::NoEdge);
        }
        Ok([self.frame.to2(a), self.frame.to2(b)])
    }
    /// Kreis oder Bogen, auf den die Ansicht senkrecht schaut: Mitte, Halbmesser und ob er ganz herumgeht.
    pub fn round(&self, e: &EdgeRef) -> Result<(V2, f64, bool), Error> {
        let (b, i) = self.state.edge(e)?;
        let s = &self.state.bodies[b].solid;
        let e = &s.edges()[i];
        let (c, n, r) = crate::model::circle_of(&s.edge_pts(e), e.closed).ok_or(Error::NoEdge)?;
        if dot(n, self.frame.n()).abs() < 0.9999 {
            return Err(Error::NoEdge);
        }
        Ok((self.frame.to2(c), r, e.closed))
    }
    /// Achse einer runden Fläche, die quer zum Blick liegt: Anfang und Ende.
    pub fn axis(&self, f: &FaceRef) -> Result<[V2; 2], Error> {
        let (b, i) = self.state.face(f)?;
        let s = &self.state.bodies[b].solid;
        let (o, a) = s.faces[i as usize].surf.axis().ok_or(Error::NoAxis)?;
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for t in (0..s.tris.len()).filter(|t| s.of[*t] == i) {
            for p in s.tri(t) {
                let h = dot(sub(p, o), a);
                (lo, hi) = (lo.min(h), hi.max(h));
            }
        }
        let l = [self.frame.to2(mad(o, a, lo)), self.frame.to2(mad(o, a, hi))];
        if dist2(l[0], l[1]) < (hi - lo) * 0.05 { Err(Error::NoAxis) } else { Ok(l) }
    }
}

/// Blickrichtung zu einem Namen: nach rechts und nach oben.
pub fn named(v: &str) -> Option<[V3; 2]> {
    let up = [0.0, 0.0, 1.0];
    Some(match v {
        "front" => [[1.0, 0.0, 0.0], up],
        "back" => [[-1.0, 0.0, 0.0], up],
        "right" => [[0.0, 1.0, 0.0], up],
        "left" => [[0.0, -1.0, 0.0], up],
        "top" => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        "bottom" => [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0]],
        "iso" => {
            let f = Frame::on([0.0; 3], [1.0, -1.0, 1.0]);
            [f.x, f.y]
        }
        _ => return None,
    })
}
impl Sheet {
    pub fn view(&self, id: u32) -> Option<&View> {
        self.views.iter().find(|v| v.id == id)
    }
    pub fn view_mut(&mut self, id: u32) -> Option<&mut View> {
        self.views.iter_mut().find(|v| v.id == id)
    }
    pub fn mark_mut(&mut self, id: u32) -> Option<&mut Mark> {
        self.marks.iter_mut().find(|m| m.id == id)
    }
    /// Ansicht, deren Linien gezeigt werden: Einzelheiten zeigen die ihrer Quelle.
    pub fn root(&self, id: u32) -> Option<&View> {
        let mut v = self.view(id)?;
        for _ in 0..8 {
            match v.look {
                Look::Detail { of, .. } => v = self.view(of)?,
                _ => return Some(v),
            }
        }
        None
    }
    fn dirs(&self, id: u32, depth: usize) -> Option<[V3; 2]> {
        if depth > 8 {
            return None;
        }
        match &self.view(id)?.look {
            Look::Plain { x, y } => {
                let x = unit(*x);
                let y = unit(sub(*y, mul(x, dot(*y, x))));
                (len(x) > 0.5 && len(y) > 0.5).then_some([x, y])
            }
            Look::Plan { .. } => Some([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
            Look::Detail { of, .. } => self.dirs(*of, depth + 1),
            Look::Section { of, line, flip } => {
                let [x, y] = self.dirs(*of, depth + 1)?;
                let n = cross(x, y);
                let u = unit2(run(line)?);
                let to3 = |v: V2| add(mul(x, v[0]), mul(y, v[1]));
                // Der Betrachter steht der Blickrichtung gegenüber.
                let back = mul(to3(sight(u, *flip)), -1.0);
                Some(if u[1].abs() > u[0].abs() + 1e-9 {
                    let up = mul(to3(u), u[1].signum());
                    [cross(up, back), up]
                } else {
                    let right = mul(to3(u), if u[0] < 0.0 { -1.0 } else { 1.0 });
                    let up = cross(back, right);
                    // Beide Richtungen stimmen: oben ist dort, wo die andere Ansicht hinschaut oder herkommt.
                    debug_assert!(dot(up, n).abs() > 0.99);
                    [right, up]
                })
            }
        }
    }
    /// Wechselt das Papier und rückt alles im gleichen Verhältnis mit.
    pub fn set_paper(&mut self, paper: V2) {
        let k = [0, 1].map(|i| paper[i] / self.setup.paper[i].max(1.0));
        self.setup.paper = paper;
        for at in self.views.iter_mut().map(|v| &mut v.at).chain(self.marks.iter_mut().filter(|m| m.view == 0).map(|m| &mut m.at)) {
            *at = [at[0] * k[0], at[1] * k[1]];
        }
    }
    /// Richtungen einer Ansicht nach rechts und nach oben.
    pub fn axes_of(&self, id: u32) -> Option<[V3; 2]> {
        self.dirs(id, 0)
    }
    pub fn scale_of(&self, v: &View) -> f64 {
        v.scale.unwrap_or(self.setup.scale).clamp(1e-4, 1e4)
    }
    /// Lage auf dem Papier, in einer Flucht mit der Ansicht, an der sie hängt.
    pub fn place(&self, id: u32) -> V2 {
        let Some(mut v) = self.view(id) else { return [0.0; 2] };
        let mut at = v.at;
        let mut open = [true; 2];
        for _ in 0..8 {
            let Some((of, k)) = v.tie else { break };
            let Some(p) = self.view(of) else { break };
            if open[k.min(1)] {
                at[k.min(1)] = p.at[k.min(1)];
            }
            // Weiter oben gilt nur noch dieselbe Richtung.
            open = [k == 0 && open[0], k != 0 && open[1]];
            v = p;
        }
        at
    }
    /// Von Millimetern der Ansicht auf das Papier: Faktor und Verschiebung.
    pub fn map(&self, id: u32) -> (f64, V2) {
        let Some(v) = self.view(id) else { return (1.0, [0.0; 2]) };
        let k = self.scale_of(v);
        let c = if let Look::Detail { at, .. } = v.look { at } else { [0.0; 2] };
        (k, sub2(self.place(id), mul2(c, k)))
    }
    /// Entfernt Ansichten mit allem, was daran hängt.
    pub fn remove_view(&mut self, id: u32) {
        self.views.retain(|v| v.id != id);
        self.marks.retain(|m| m.view != id);
        for v in &mut self.views {
            if v.tie.is_some_and(|t| t.0 == id) {
                v.tie = None;
            }
        }
        let next = self.views.iter().find(|v| matches!(v.look, Look::Section { of, .. } | Look::Detail { of, .. } if of == id)).map(|v| v.id);
        if let Some(n) = next {
            self.remove_view(n);
        }
    }
    /// Nächster freier Buchstabe für Schnitte, Einzelheiten und Bezüge. I und O sind zu leicht zu verwechseln.
    pub fn letter(&self) -> String {
        let used = |s: &str| self.views.iter().any(|v| v.label == s) || self.marks.iter().any(|m| matches!(&m.what, What::Datum { letter, .. } if letter == s));
        let all: Vec<char> = ('A'..='Z').filter(|c| !matches!(c, 'I' | 'O' | 'Q')).collect();
        all.iter().map(|c| c.to_string()).chain(all.iter().map(|c| format!("{c}{c}"))).find(|s| !used(s)).unwrap_or_default()
    }

    /// Rechnet, was eine Ansicht zeigt. `bodies` sind die sichtbaren Körper an ihrem Platz.
    pub fn show(&self, id: u32, bodies: &[(BodyId, Arc<Solid>)]) -> Option<Shown> {
        let v = self.root(id)?;
        let [x, y] = self.dirs(v.id, 0)?;
        let list: Vec<&(BodyId, Arc<Solid>)> = bodies.iter().filter(|b| v.only.is_empty() || v.only.contains(&b.0)).collect();
        let mut all = Bounds::default();
        bodies.iter().for_each(|b| all.join(&b.1.bounds()));
        // Ist das ganze Teil woandershin gewandert, geht die Zeichnung mit.
        let (a, z) = (all.min, all.max);
        let o = if (0..3).all(|i| self.center[i] >= a[i] - 1e-6 && self.center[i] <= z[i] + 1e-6) { self.center } else { all.center() };
        let frame = Frame { o, x, y };
        let mut state = State::default();
        let mut caps = vec![];
        let knife = match &v.look {
            Look::Section { of, line, flip } => {
                let [px, py] = self.dirs(*of, 0)?;
                Some(knife(&Frame { o, x: px, y: py }, line, *flip, len(all.size()) * 2.0 + 10.0)?)
            }
            Look::Plan { h } => {
                let r = len(all.size()) + 10.0;
                let f = Frame { o: [o[0], o[1], a[2] + h.max(1e-3)], ..Frame::XY };
                Some(prism(&Region::new(Loop::polygon(vec![[-r, -r], [r, -r], [r, r], [-r, r]]), vec![]), &f, [0.0, r * 2.0], 0.0, KNIFE).ok()?)
            }
            _ => None,
        };
        if let Some(knife) = knife {
            for (id, s) in list {
                match boolean(s, &knife, Op::Cut) {
                    Ok(c) if !c.is_empty() => state.bodies.push(Body { id: *id, solid: Arc::new(c) }),
                    Ok(_) => {}
                    // Lässt er sich nicht schneiden, bleibt er ganz.
                    Err(_) => state.bodies.push(Body { id: *id, solid: s.clone() }),
                }
            }
            let n = frame.n();
            for (i, b) in state.bodies.iter().enumerate() {
                let s = &b.solid;
                let cap = |f: u32| s.faces[f as usize].name.feat == KNIFE && matches!(s.faces[f as usize].surf, Surf::Plane { n: m, .. } if dot(m, n).abs() > 0.999);
                let mut half: std::collections::HashSet<(u32, u32)> = Default::default();
                for (t, f) in s.tris.iter().zip(&s.of).filter(|x| cap(*x.1)) {
                    for k in 0..3 {
                        let (p, q) = (t[k], t[(k + 1) % 3]);
                        // Innere Kanten kommen in beiden Richtungen vor.
                        if !half.remove(&(q, p)) {
                            half.insert((p, q));
                        }
                    }
                    _ = f;
                }
                let mut segs: Vec<_> = half.into_iter().collect();
                segs.sort_unstable();
                let loops: Vec<Vec<V2>> = join(&segs).into_iter().map(|l| l.into_iter().map(|p| frame.to2(s.verts[p as usize])).collect()).collect();
                if !loops.is_empty() {
                    caps.push((i, loops));
                }
            }
        } else {
            state.bodies = list.into_iter().map(|b| Body { id: b.0, solid: b.1.clone() }).collect();
        }
        let parts: Vec<(BodyId, &Solid)> = state.bodies.iter().map(|b| (b.id, &*b.solid)).collect();
        // Knicke im Schnittverlauf sind keine Kanten des Teils.
        let skip = |s: &Solid, e: usize| s.edges()[e].faces.iter().all(|f| s.faces[*f as usize].name.feat == KNIFE);
        let strokes = lines::draw(&parts, &frame, v.hidden, v.soft, &skip);
        let mut b = Bounds::default();
        strokes.iter().flat_map(|s| s.path.points(0.1)).for_each(|p| b.add([p[0], p[1], 0.0]));
        if b.is_empty() {
            b.add([0.0; 3]);
        }
        Some(Shown { frame, state, strokes, caps, lo: [b.min[0], b.min[1]], hi: [b.max[0], b.max[1]] })
    }
    /// Alles, wovon das Ergebnis von [`Sheet::show`] abhängt, außer den Körpern.
    pub fn show_key(&self, id: u32) -> Option<String> {
        let v = self.root(id)?;
        let mut s = format!("{:?}{:?}{}{}{:?}", self.dirs(v.id, 0)?, v.look, v.hidden, v.soft, v.only);
        if let Look::Section { of, .. } = &v.look {
            s += &format!("{:?}", self.dirs(*of, 0)?);
        }
        Some(s)
    }
}
/// Hauptrichtung eines Schnittverlaufs: die seines ersten Stücks.
fn run(line: &[V2]) -> Option<V2> {
    let d = sub2(*line.get(1)?, *line.first()?);
    (len2(d) > 1e-9).then_some(d)
}
/// Blickrichtung quer zur Schnittlinie.
pub fn sight(u: V2, flip: bool) -> V2 {
    mul2(perp(u), if flip { -1.0 } else { 1.0 })
}
/// Körper, der alles wegnimmt, was vor dem Schnitt liegt.
fn knife(f: &Frame, line: &[V2], flip: bool, r: f64) -> Option<Solid> {
    let u = unit2(run(line)?);
    let to = mul2(sight(u, flip), -1.0);
    let n = line.len();
    let end = unit2(sub2(line[n - 1], line[n - 2]));
    let mut p = vec![add2(line[0], mul2(u, -r))];
    p.extend(&line[1..n - 1]);
    // Endet der Verlauf zum Betrachter hin, bleibt der Rest davor stehen: ein halber Schnitt.
    if dot2(end, to) > 0.9 {
        p.extend([line[n - 2], add2(line[n - 2], mul2(to, r * 2.0))]);
        p.dedup();
    } else {
        let e = add2(line[n - 1], mul2(u, r));
        p.extend([e, add2(e, mul2(to, r * 2.0))]);
    }
    p.push(add2(p[0], mul2(to, r * 2.0)));
    prism(&Region::new(Loop::polygon(p), vec![]), f, [-r, r], 0.0, KNIFE).ok()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::make::{Prim, primitive};
    use lines::Sort;

    /// Platte mit einer Durchgangsbohrung und einer Sackbohrung.
    pub fn plate() -> Vec<(BodyId, Arc<Solid>)> {
        let at = |x: f64, z: f64| Frame { o: [x, 0.0, z], ..Frame::XY };
        let s = primitive(Prim::Box, [60.0, 30.0, 10.0], &Frame::XY, 1).unwrap();
        let s = boolean(&s, &primitive(Prim::Cylinder, [10.0, 30.0, 0.0], &at(-15.0, -5.0), 2).unwrap(), Op::Cut).unwrap();
        let s = boolean(&s, &primitive(Prim::Cylinder, [8.0, 30.0, 0.0], &at(15.0, 4.0), 3).unwrap(), Op::Cut).unwrap();
        vec![(BodyId(1, 0), Arc::new(s))]
    }
    pub fn view(id: u32, name: &str, at: V2) -> View {
        let [x, y] = named(name).unwrap();
        View { id, look: Look::Plain { x, y }, at, scale: None, tie: None, hidden: true, soft: false, label: String::new(), only: vec![] }
    }
    pub fn sheet() -> Sheet {
        Sheet { id: 1, name: "Blatt 1".into(), setup: Setup::default(), center: [0.0, 0.0, 5.0], views: vec![view(2, "top", [100.0, 150.0])], marks: vec![], table: false }
    }

    #[test]
    fn section_shows_the_cut_faces() {
        let b = plate();
        let mut s = sheet();
        s.views.push(View { look: Look::Section { of: 2, line: vec![[-40.0, 0.0], [40.0, 0.0]], flip: false }, label: "A".into(), tie: Some((2, 0)), hidden: false, ..view(3, "top", [10.0, 220.0]) });
        let v = s.show(3, &b).unwrap();
        // Die Sackbohrung teilt die Fläche nicht, die durchgehende schon.
        assert_eq!((v.caps.len(), v.caps[0].1.len()), (1, 2), "{:?}", v.caps);
        let area: f64 = v.caps[0].1.iter().map(|l| crate::make::area2(&l[..l.len() - 1])).sum();
        assert!((area.abs() - (600.0 - 100.0 - 48.0)).abs() < 0.1, "{area}");
        assert_eq!(s.place(3), [100.0, 220.0]);
        // Blick nach hinten: rechts bleibt rechts, oben ist die Oberseite.
        assert!(dist(v.frame.x, [1.0, 0.0, 0.0]) < 1e-9 && dist(v.frame.y, [0.0, 0.0, 1.0]) < 1e-9, "{:?}", v.frame);
        // Senkrechte Linie, Blick nach links und nach rechts
        for (flip, x) in [(false, 1.0), (true, -1.0)] {
            s.views[1].look = Look::Section { of: 2, line: vec![[-15.0, -20.0], [-15.0, 20.0]], flip };
            let v = s.show(3, &b).unwrap();
            assert!(dist(v.frame.n(), [x, 0.0, 0.0]) < 1e-9 && dist(v.frame.y, [0.0, 1.0, 0.0]) < 1e-9, "{:?}", v.frame);
            assert_eq!(v.caps[0].1.len(), 2);
        }
        s.remove_view(2);
        assert!(s.views.is_empty());
    }
    #[test]
    fn stepped_and_half_sections() {
        let b = plate();
        let mut s = sheet();
        s.views.push(View { look: Look::Section { of: 2, line: vec![[-40.0, 0.0], [0.0, 0.0], [0.0, 8.0], [40.0, 8.0]], flip: false }, ..view(3, "top", [0.0; 2]) });
        let v = s.show(3, &b).unwrap();
        // Zwei Flächen links der Bohrung und eine hinter dem Knick; rechts geht der Schnitt neben der Sackbohrung vorbei.
        assert_eq!(v.caps[0].1.len(), 3);
        assert!(!v.strokes.iter().any(|x| x.sort == Sort::Seen && matches!(&x.path, Path::Poly(p) if p.iter().all(|p| p[0].abs() < 1e-6))), "{:?}", v.strokes);
        s.views[1].look = Look::Section { of: 2, line: vec![[-40.0, 0.0], [0.0, 0.0], [0.0, -40.0]], flip: false };
        let v = s.show(3, &b).unwrap();
        let wide = v.caps[0].1.iter().flatten().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
        assert!(wide.abs() < 1e-6, "{wide}");
        assert!((v.hi[0] - 30.0).abs() < 1e-6);
    }
}
