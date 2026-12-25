//! Was in einer Ansicht unter dem Zeiger liegt, und welches Maß daraus wird.

use super::lines::Src;
use super::*;
use crate::make::inside;

/// Getroffene Stelle.
#[derive(Clone, PartialEq, Debug)]
pub enum Hit {
    Spot(Spot),
    /// Gerade Kante.
    Line(EdgeRef),
    /// Kreis oder Bogen von vorn; `true` für volle Kreise.
    Round(EdgeRef, bool),
    /// Voller Kreis von der Seite, zu sehen als Strich.
    Side(EdgeRef),
    /// Andere Kurve.
    Curve(EdgeRef),
}
impl Hit {
    pub fn edge(&self) -> Option<EdgeRef> {
        match self {
            Hit::Line(e) | Hit::Round(e, _) | Hit::Side(e) | Hit::Curve(e) => Some(*e),
            Hit::Spot(_) => None,
        }
    }
}
impl Shown {
    fn make(&self, b: BodyId, i: usize) -> Option<(EdgeRef, &Solid)> {
        let s = &self.state.body(b).ok()?.solid;
        Some((EdgeRef::to(b, s, s.edges().get(i)?), s))
    }
    fn kind(&self, e: EdgeRef) -> Hit {
        let full = |(b, i): (usize, usize)| self.state.bodies[b].solid.edges()[i].closed;
        if self.line(&e).is_ok_and(|l| dist2(l[0], l[1]) > 1e-6) {
            return Hit::Line(e);
        }
        if let Ok(r) = self.round(&e) {
            return Hit::Round(e, r.2);
        }
        match self.state.edge(&e) {
            Ok(x) if full(x) => {
                let (s, k) = (&self.state.bodies[x.0].solid, x.1);
                let p = s.edge_pts(&s.edges()[k]);
                // Genau von der Seite wird der Kreis zum Strich.
                match crate::model::circle_of(&p, true) {
                    Some((_, n, _)) if dot(n, self.frame.n()).abs() < 1e-4 => Hit::Side(e),
                    _ => Hit::Curve(e),
                }
            }
            _ => Hit::Curve(e),
        }
    }
    /// Kante hinter einer Linie. Umrisse runder Flächen haben keine eigene und nehmen den Kreis am Ende der Fläche.
    fn source(&self, src: Src) -> Option<(EdgeRef, bool)> {
        match src {
            Src::Edge(b, i) => Some((self.make(b, i)?.0, false)),
            Src::Face(b, f) => {
                let s = &self.state.body(b).ok()?.solid;
                let i = s.edges().iter().position(|e| e.closed && e.faces.contains(&f))?;
                Some((self.make(b, i)?.0, true))
            }
        }
    }
    /// Enden, Mitten und äußerste Punkte aller gezeigten Kanten.
    pub fn points(&self) -> Vec<(V2, Spot)> {
        let mut out: Vec<(V2, Spot)> = vec![];
        let mut add = |s: Spot| {
            if let Ok(p) = self.spot(&s) {
                if !out.iter().any(|o| dist2(o.0, p) < 1e-6) {
                    out.push((p, s));
                }
            }
        };
        for x in &self.strokes {
            let Src::Edge(b, i) = x.src else { continue };
            let Some((e, s)) = self.make(b, i) else { continue };
            match self.kind(e) {
                Hit::Line(_) => {
                    let p = &s.edges()[i].pts;
                    [p[0], p[p.len() - 1]].into_iter().for_each(|v| add(Spot::Point(PointRef::corner(b, s, v))));
                }
                Hit::Round(_, full) => {
                    add(Spot::Point(PointRef::Edge(e)));
                    if !full {
                        [0.0, 1.0].into_iter().for_each(|t| add(Spot::On(e, t)));
                    }
                }
                Hit::Side(_) => {
                    let l = x.path.points(0.1);
                    let d = unit2(sub2(l[l.len() - 1], l[0]));
                    [d, mul2(d, -1.0)].into_iter().for_each(|d| add(Spot::Rim(e, d)));
                }
                _ => {}
            }
        }
        out
    }
    /// Das Nächste in höchstens `r` Millimetern Abstand; Punkte gehen vor.
    pub fn near(&self, points: &[(V2, Spot)], at: V2, r: f64) -> Option<Hit> {
        if let Some(p) = points.iter().filter(|p| dist2(p.0, at) < r).min_by(|a, b| dist2(a.0, at).total_cmp(&dist2(b.0, at))) {
            return Some(Hit::Spot(p.1.clone()));
        }
        let l = self.strokes.iter().filter_map(|s| Some((s.path.dist(at), s)).filter(|x| x.0 < r)).min_by(|a, b| a.0.total_cmp(&b.0))?.1;
        let (e, rim) = self.source(l.src)?;
        Some(match self.kind(e) {
            Hit::Side(e) => Hit::Side(e),
            h if !rim => h,
            _ => return None,
        })
    }
    /// Stelle auf der Fläche, die an dieser Stelle zu sehen ist.
    pub fn face_at(&self, at: V2) -> Option<FaceRef> {
        let mut best: Option<(f64, FaceRef)> = None;
        for b in &self.state.bodies {
            let s = &b.solid;
            for (i, _) in s.tris.iter().enumerate() {
                let t = s.tri(i);
                let q = t.map(|p| self.frame.to2(p));
                let n = s.tri_normal(i);
                let w = dot(n, self.frame.n());
                if w < 1e-6 || !inside(&q, at) {
                    continue;
                }
                let p = self.frame.at(at);
                let p = mad(p, self.frame.n(), dot(sub(t[0], p), n) / w);
                let h = self.frame.height(p);
                if best.as_ref().is_none_or(|b| h > b.0) {
                    best = Some((h, FaceRef { body: b.id, name: Some(s.faces[s.of[i] as usize].name), at: p }));
                }
            }
        }
        best.map(|b| b.1)
    }
    /// Stelle für Hinweise und Zeichen: auf der nächsten Kante, sonst auf der Fläche.
    pub fn touch(&self, points: &[(V2, Spot)], at: V2, r: f64) -> Option<Spot> {
        match self.near(points, at, r) {
            Some(Hit::Spot(s)) => Some(s),
            Some(h) => {
                let e = h.edge()?;
                let (b, i) = self.state.edge(&e).ok()?;
                let s = &self.state.bodies[b].solid;
                let p: Vec<V2> = s.edge_pts(&s.edges()[i]).into_iter().map(|p| self.frame.to2(p)).collect();
                let k = (0..p.len() - 1).min_by(|a, b| seg_dist(p[*a], p[a + 1], at).total_cmp(&seg_dist(p[*b], p[b + 1], at)))?;
                // Als Anteil der Länge im Raum, denn so wird die Stelle auch wieder gefunden.
                let q = s.edge_pts(&s.edges()[i]);
                let l: Vec<f64> = q.windows(2).map(|w| dist(w[0], w[1])).collect();
                let d = sub2(p[k + 1], p[k]);
                let t = (dot2(sub2(at, p[k]), d) / dot2(d, d).max(1e-300)).clamp(0.0, 1.0);
                Some(Spot::On(e, (l[..k].iter().sum::<f64>() + l[k] * t) / l.iter().sum::<f64>().max(1e-300)))
            }
            None => self.face_at(at).map(Spot::Face),
        }
    }
    fn ends(&self, e: &EdgeRef) -> Option<[Spot; 2]> {
        let (b, i) = self.state.edge(e).ok()?;
        let (id, s) = (self.state.bodies[b].id, &self.state.bodies[b].solid);
        let p = &s.edges()[i].pts;
        Some([p[0], p[p.len() - 1]].map(|v| Spot::Point(PointRef::corner(id, s, v))))
    }
    /// Maß aus einer oder zwei Stellen. `at` ist der Zeiger; er entscheidet, ob waagerecht, senkrecht oder schräg gemessen wird.
    pub fn dim(&self, hits: &[Hit], at: V2) -> Option<What> {
        let text = Text::default;
        let between = |a: Spot, b: Spot, round: bool| -> Option<What> {
            let (p, q) = (self.spot(&a).ok()?, self.spot(&b).ok()?);
            let d = sub2(q, p);
            if len2(d) < 1e-6 {
                return None;
            }
            let (lo, hi) = ([p[0].min(q[0]), p[1].min(q[1])], [p[0].max(q[0]), p[1].max(q[1])]);
            let within = |k: usize| at[k] >= lo[k] && at[k] <= hi[k];
            let way = if d[1].abs() < 1e-6 {
                Way::Flat
            } else if d[0].abs() < 1e-6 {
                Way::Upright
            } else if within(0) && !within(1) {
                Way::Flat
            } else if within(1) && !within(0) {
                Way::Upright
            } else {
                Way::Along
            };
            Some(What::Length { a, b, way, round, text: text() })
        };
        // Abstand senkrecht zu einer Kante
        let across = |e: &EdgeRef, s: Spot| -> Option<What> {
            let [a, b] = self.line(e).ok()?;
            let q = self.spot(&s).ok()?;
            let d = sub2(b, a);
            let foot = Spot::On(*e, dot2(sub2(q, a), d) / dot2(d, d));
            let way = if d[1].abs() < 1e-6 { Way::Upright } else if d[0].abs() < 1e-6 { Way::Flat } else { Way::Along };
            (cross2(unit2(d), sub2(q, a)).abs() > 1e-6).then(|| What::Length { a: foot, b: s, way, round: false, text: text() })
        };
        let center = |h: &Hit| match h {
            Hit::Spot(s) => Some(s.clone()),
            Hit::Round(e, _) | Hit::Side(e) => Some(Spot::Point(PointRef::Edge(*e))),
            _ => None,
        };
        match hits {
            [Hit::Line(e)] => {
                let [a, b] = self.ends(e)?;
                between(a, b, false)
            }
            [Hit::Round(e, full)] => Some(What::Round { edge: *e, radius: !full, text: text() }),
            [Hit::Side(e)] => {
                let (b, i) = self.state.edge(e).ok()?;
                let s = &self.state.bodies[b].solid;
                let p: Vec<V2> = s.edge_pts(&s.edges()[i]).into_iter().map(|p| self.frame.to2(p)).collect();
                let far = p.iter().max_by(|a, b| dist2(**a, p[0]).total_cmp(&dist2(**b, p[0])))?;
                let d = unit2(sub2(*far, p[0]));
                between(Spot::Rim(*e, mul2(d, -1.0)), Spot::Rim(*e, d), true)
            }
            [Hit::Line(a), Hit::Line(b)] => {
                let (p, q) = (self.line(a).ok()?, self.line(b).ok()?);
                if cross2(unit2(sub2(p[1], p[0])), unit2(sub2(q[1], q[0]))).abs() > 1e-4 {
                    return Some(What::Angle { a: *a, b: *b, text: text() });
                }
                across(a, self.ends(b)?[0].clone())
            }
            [Hit::Line(e), h] | [h, Hit::Line(e)] => across(e, center(h)?),
            [a, b] => between(center(a)?, center(b)?, false),
            _ => None,
        }
    }
}
/// Verkleinert Text zu Dreiecken; Großbuchstaben haben die Höhe 1.
pub fn letters(text: &str, bold: bool) -> (Vec<V2>, Vec<[u32; 3]>) {
    let l = marks::glyphs(text, bold);
    let depth: Vec<usize> = (0..l.len()).map(|i| (0..l.len()).filter(|j| *j != i && inside(&l[*j], l[i][0])).count()).collect();
    let (mut pts, mut tris) = (vec![], vec![]);
    for i in (0..l.len()).filter(|i| depth[*i] % 2 == 0 && l[*i].len() > 2) {
        let holes = (0..l.len()).filter(|j| depth[*j] == depth[i] + 1 && inside(&l[i], l[*j][0])).map(|j| Loop::polygon(l[j].clone())).collect();
        let r = Region::new(Loop::polygon(l[i].clone()), holes);
        let n = pts.len() as u32;
        tris.extend(r.fill().into_iter().map(|t| t.map(|v| v + n)));
        pts.extend(r.loops().flat_map(|l| l.pts.clone()));
    }
    (pts, tris)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{plate, sheet, view};
    use super::*;

    #[test]
    fn picks_become_dimensions() {
        let b = plate();
        let mut s = sheet();
        s.views.push(view(3, "front", [0.0; 2]));
        let v = s.show(2, &b).unwrap();
        let pts = v.points();
        let hit = |at: V2| v.near(&pts, at, 0.5).unwrap();
        assert!(matches!(hit([-15.0, 5.1]), Hit::Round(_, true)));
        assert!(matches!(hit([-15.0, 0.1]), Hit::Spot(Spot::Point(PointRef::Edge(_)))));
        assert!(matches!(hit([-29.9, 14.8]), Hit::Spot(Spot::Point(PointRef::Corner { .. }))));
        let long = |w: Option<What>| if let Some(What::Length { a, b, way, .. }) = w { let d = sub2(v.spot(&b).unwrap(), v.spot(&a).unwrap()); (way, match way { Way::Flat => d[0].abs(), Way::Upright => d[1].abs(), Way::Along => len2(d) }) } else { panic!("{w:?}") };
        let (top, left) = (hit([5.0, 15.1]), hit([-30.1, 3.0]));
        let near = |a: (Way, f64), w: Way, l: f64| assert!(a.0 == w && (a.1 - l).abs() < 1e-6, "{a:?}");
        near(long(v.dim(std::slice::from_ref(&top), [0.0, 20.0])), Way::Flat, 60.0);
        near(long(v.dim(&[hit([-15.0, 5.0]), hit([15.0, 4.0])], [0.0, 20.0])), Way::Flat, 30.0);
        near(long(v.dim(&[left.clone(), hit([15.0, 0.0])], [0.0, 20.0])), Way::Flat, 45.0);
        near(long(v.dim(&[top.clone(), hit([5.0, -15.0])], [40.0, 0.0])), Way::Upright, 30.0);
        assert!(matches!(v.dim(&[top, left], [0.0; 2]), Some(What::Angle { .. })));
        assert!(matches!(v.dim(&[hit([-15.0, 5.0])], [0.0; 2]), Some(What::Round { radius: false, .. })));
        // Zwei Ecken: Der Zeiger entscheidet die Richtung.
        let two = [hit([-30.0, -15.0]), hit([30.0, 15.0])];
        near(long(v.dim(&two, [0.0, 30.0])), Way::Flat, 60.0);
        near(long(v.dim(&two, [40.0, 0.0])), Way::Upright, 30.0);
        near(long(v.dim(&two, [40.0, 30.0])), Way::Along, 4500f64.sqrt());
        // Von vorn ist die Bohrung nur an ihren Umrissen zu fassen und wird trotzdem ein Durchmesser.
        let v = s.show(3, &b).unwrap();
        let h = v.near(&v.points(), [-20.0, 0.0], 0.5).unwrap();
        assert!(matches!(h, Hit::Side(_)));
        let Some(What::Length { a, b, round: true, .. }) = v.dim(&[h], [0.0; 2]) else { panic!() };
        assert!((dist2(v.spot(&a).unwrap(), v.spot(&b).unwrap()) - 10.0).abs() < 1e-3);
        // Stelle auf Kante und Fläche
        let Some(Spot::On(_, t)) = v.touch(&v.points(), [10.0, 5.0], 0.5) else { panic!() };
        assert!((t - 2.0 / 3.0).abs() < 1e-6 || (t - 1.0 / 3.0).abs() < 1e-6, "{t}");
        let f = v.touch(&v.points(), [0.0, 1.0], 0.5).unwrap();
        assert!(matches!(f, Spot::Face(_)) && dist2(v.spot(&f).unwrap(), [0.0, 1.0]) < 1e-6);
        let (p, t) = letters("B%8", false);
        assert!(p.len() > 30 && t.len() > 30);
    }
}
