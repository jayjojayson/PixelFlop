//! Maße an Linien, Kreisen und Ecken: beim Skizzieren immer lesbar und mit einem Klick zu ändern.
//! Sie stehen nur in der Skizze; für Zeichnung und Ausgabe ist das Werkzeug „Bemaßen“ da.

use super::*;

/// Mehr Zahlen machen eine große Skizze nur unleserlich; dann zählt die Auswahl.
const MANY: usize = 400;

/// Wessen Wert gerade getippt wird.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Of {
    Rule(Id),
    Size(Gauge),
}
/// Eine Zahl an ihrem Platz im Fenster.
pub struct Size {
    pub gauge: Gauge,
    pub curve: Option<Id>,
    pub rect: Rect,
}

pub(super) fn text(sk: &Sketch, g: &Gauge) -> String {
    let v = num(sk.measure(g));
    match g {
        Gauge::Angle(..) => format!("{v}°"),
        Gauge::Diameter(_) => format!("⌀{v} mm"),
        Gauge::Radius(_) => format!("R{v} mm"),
        _ => format!("{v} mm"),
    }
}

impl SketchEdit {
    pub(super) fn size_at(&self, m: Pos2) -> Option<usize> {
        self.sizes.iter().rposition(|s| s.rect.expand(2.0).contains(m))
    }
    pub(super) fn size_edit(&mut self, i: usize) {
        let g = self.sizes[i].gauge;
        // Eine getippte Formel soll wieder als Formel erscheinen.
        let old = self.sk.sized(&g).and_then(|i| match &self.sk.rules[&i] {
            Rule::Dim { gauge, value, driven: false, .. } if *gauge == g => Some(value.0.clone()),
            _ => None,
        });
        self.edit = Some((Of::Size(g), old.unwrap_or_else(|| show((self.sk.measure(&g) * 1000.0).round() / 1000.0)), true));
    }
    /// Setzt eine Länge oder einen Winkel; ein leerer Text gibt das Maß wieder frei.
    pub fn set_size(&mut self, g: Gauge, text: &str) {
        let n = Num(text.trim().to_string());
        // Unverändert bestätigt, soll nichts festgelegt werden.
        let same = n.plain().is_some_and(|x| (x - (self.sk.measure(&g) * 1000.0).round() / 1000.0).abs() < 1e-9);
        if same && self.sk.sized(&g).is_none() {
            return;
        }
        self.change(|s, v| {
            if n.0.is_empty() {
                s.loosen(&g);
                return Ok(());
            }
            s.resize(g, n, v)
        });
    }
    /// Zeigt alle Maße an ihren Linien und merkt sich, wo sie stehen.
    pub(super) fn show_sizes(&mut self, p: &Painter, eye: &Eye, over: Option<usize>) {
        let k = tk();
        let over = over.map(|i| self.sizes[i].gauge);
        let edited = if let Some((Of::Size(g), ..)) = &self.edit { Some(*g) } else { None };
        let mut out: Vec<Size> = vec![];
        if !self.opt.sizes && edited.is_none() {
            self.sizes = out;
            return;
        }
        let many = self.sk.curves.len() > MANY;
        let hubs = if many { Default::default() } else { self.sk.hubs() };
        let to = |q: V2| eye.to(self.frame.at(q));
        // Bemaßungen aus dem Werkzeug stehen schon da.
        let shown = |g: &Gauge| self.sk.sized(g).is_some_and(|i| matches!(self.sk.rules[&i], Rule::Dim { quiet: false, .. }));
        let mut put = |g: Gauge, curve: Option<Id>, at: &dyn Fn(Vec2) -> Pos2, must: bool| {
            let set = self.sk.sized(&g).is_some();
            let hot = over == Some(g);
            // Grün hebt die Zahlen von Linien und Raster ab, festgelegte sind kräftiger.
            let col = if hot { k.accent2 } else { k.ok };
            let l = p.layout_no_wrap(text(&self.sk, &g), if set { semibold(13.0) } else { FontId::proportional(13.0) }, col);
            let r = Rect::from_center_size(at(l.size()), l.size() + vec2(8.0, 2.0));
            let taken = out.iter().any(|s| s.rect.intersects(r)) || self.labels.iter().any(|s| s.1.intersects(r));
            if (taken && !must) || !eye.r.intersects(r) {
                return;
            }
            if edited != Some(g) {
                p.rect_filled(r, k.rad(0.5), if hot { k.soft } else { k.panel.gamma_multiply(0.8) });
                p.galley(r.min + vec2(4.0, 1.0), l, col);
            }
            out.push(Size { gauge: g, curve, rect: r });
        };
        for (i, g) in self.sk.lengths() {
            let must = self.sel.contains(&i) || self.hover == Some(i) || edited == Some(g);
            if (many && !must) || shown(&g) {
                continue;
            }
            match g {
                Gauge::Dist(a, b) => {
                    let (Some(a), Some(b)) = (to(self.sk.pt(a)), to(self.sk.pt(b))) else { continue };
                    let d = b - a;
                    if d.length() < 26.0 && !must {
                        continue;
                    }
                    let n = self.outward(i, &hubs, eye).unwrap_or_else(|| vec2(d.y, -d.x).normalized());
                    // Quer zur Linie zählt bei senkrechten Linien die Breite der Zahl.
                    put(g, Some(i), &|s: Vec2| a.lerp(b, 0.5) + n * (7.0 + n.x.abs() * s.x / 2.0 + n.y.abs() * s.y / 2.0), must);
                }
                Gauge::Diameter(c) | Gauge::Radius(c) => {
                    let Some((m, r)) = self.sk.round(c) else { continue };
                    let q = if let Gauge::Diameter(_) = g {
                        polar(m, r, math::PI / 4.0)
                    } else {
                        let l = self.sk.trace(c);
                        l[l.len() / 2]
                    };
                    let (Some(q), Some(m)) = (to(q), to(m)) else { continue };
                    if q.distance(m) < 10.0 && !must {
                        continue;
                    }
                    let n = (q - m).normalized();
                    put(g, Some(i), &|s: Vec2| q + n * (6.0 + n.x.abs() * s.x / 2.0 + n.y.abs() * s.y / 2.0), must);
                }
                _ => {}
            }
        }
        if !many {
            let mut v: Vec<(Id, Gauge)> = self.sk.corners();
            // Getippte Winkel zur Waagerechten, dazu der Winkel einer einzeln gewählten Linie.
            let one = if let [l] = self.sel[..] { self.sk.line(l).filter(|_| l > AXIS_Y).map(|_| l) } else { None };
            let level = self.sk.rules.values().filter_map(|r| if let Rule::Dim { gauge: g @ Gauge::Angle(l, AXIS_X, _), quiet: true, .. } = r { Some((*l, *g)) } else { None });
            let mut flat: Vec<(Id, Gauge)> = level.collect();
            if let Some(l) = one.filter(|l| !flat.iter().any(|x| x.0 == *l) && !self.sk.rules.values().any(|r| matches!(r, Rule::Horizontal(i) | Rule::Vertical(i) if i == l))) {
                flat.push((l, Gauge::Angle(l, AXIS_X, false)));
            }
            v.extend(flat.iter().filter_map(|(l, g)| Some((self.sk.ends(*l)?[0], *g))));
            for (o, g) in v {
                let Gauge::Angle(l, m, _) = g else { continue };
                if shown(&g) {
                    continue;
                }
                let o = self.sk.pt(o);
                let Some(q) = to(o) else { continue };
                // Strahlen vom Eckpunkt weg, im Fenster.
                let ray = |i: Id| -> Option<Vec2> {
                    let e = if i == AXIS_X {
                        [o[0] + eye.px() * 60.0, o[1]]
                    } else {
                        let (a, b) = self.sk.line(i)?;
                        if dist2(a, o) > dist2(b, o) { a } else { b }
                    };
                    Some(to(e)? - q)
                };
                let (Some(a), Some(b)) = (ray(l), ray(m)) else { continue };
                let must = edited == Some(g);
                if a.length().min(b.length()) < 34.0 && !must {
                    continue;
                }
                let (w, turn) = (a.angle(), (b.angle() - a.angle() + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI);
                let arc: Vec<Pos2> = (0..=16).map(|i| q + Vec2::angled(w + turn * i as f32 / 16.0) * 16.0).collect();
                p.add(Shape::line(arc, Stroke::new(1.0, k.muted)));
                let n = Vec2::angled(w + turn / 2.0);
                put(g, None, &|s: Vec2| q + n * (20.0 + n.x.abs() * s.x / 2.0 + n.y.abs() * s.y / 2.0), must);
            }
        }
        self.sizes = out;
    }
    /// Richtung im Fenster, die von einer Linie aus vom Rest ihrer Form wegzeigt.
    pub(super) fn outward(&self, i: Id, hubs: &std::collections::BTreeMap<Id, V2>, eye: &Eye) -> Option<Vec2> {
        let (a, b) = self.sk.line(i)?;
        let to = |q: V2| eye.to(self.frame.at(q));
        let d = to(b)? - to(a)?;
        let n = vec2(d.y, -d.x).normalized();
        let away = to(lerp2(a, b, 0.5))? - to(*hubs.get(&i)?)?;
        let side = n.dot(away);
        // Eine einzelne Linie trägt ihre Zahl oben oder links.
        Some(if side.abs() > 0.5 { n * side.signum() } else if n.y > 0.01 || (n.y.abs() <= 0.01 && n.x > 0.0) { -n } else { n })
    }
    /// Platz eines Maßfelds an der Form, die gerade entsteht.
    pub(super) fn field_spot(&self, i: usize, c: V2, eye: &Eye) -> Option<Pos2> {
        use CadCmd::*;
        let to = |q: V2| eye.to(self.frame.at(q));
        if self.tool == Shift {
            return self.gizmo_spot(i, eye);
        }
        if self.corners() {
            let q = self.sel.iter().rev().find_map(|i| self.sk.points.get(i))?;
            return Some(to(*q)? - vec2(0.0, 30.0));
        }
        let p = self.pts.last()?.p;
        let (a, b) = (to(p)?, to(c)?);
        let away = |m: Pos2, n: Vec2| m + n * (16.0 + n.x.abs() * 40.0);
        Some(match (self.tool, i, self.pts.len()) {
            (DrawRect | DrawRectMid, ..) => {
                // Breite über oder unter der Form, Höhe daneben, immer auf der Seite des Startpunkts.
                let s = vec2(if b.x < a.x { 1.0 } else { -1.0 }, if b.y < a.y { 1.0 } else { -1.0 });
                let far = if self.tool == DrawRectMid { a + (a - b) } else { a };
                if i == 0 { away(pos2((far.x + b.x) / 2.0, far.y), vec2(0.0, s.y)) } else { away(pos2(far.x, (far.y + b.y) / 2.0), vec2(s.x, 0.0)) }
            }
            // An der Mitte, auf der Seite, die der Zeiger nicht braucht.
            (DrawCircle | DrawPolygon, ..) => a + vec2(0.0, if b.y < a.y { 24.0 } else { -24.0 }),
            (DrawLine | PolygonSide, ..) | (DrawRect3 | DrawArc | DrawArcMid | DrawSlot | DrawEllipse | SlotArc | DrawConic, _, 1) => {
                let d = b - a;
                if d.length() < 60.0 {
                    return None;
                }
                let n = vec2(d.y, -d.x).normalized();
                let n = if n.y > 0.0 { -n } else { n };
                if i == 0 { away(a.lerp(b, 0.5), n) } else { away(a - d.normalized() * 14.0, -n) }
            }
            _ => return None,
        })
    }
    /// Fensterpunkt einer Zahl, für Tests.
    pub fn size_spot(&self, g: Gauge) -> Option<Pos2> {
        self.sizes.iter().find(|s| s.gauge == g).map(|s| s.rect.center())
    }
}
