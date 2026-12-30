//! Gestrichelte Hilfslinien: Ausrichtung an Punkten, Mitten und berührten Stellen, Verlängerung und Lot von Linien.

use super::*;

/// So viele berührte Stellen merkt sich die Skizze.
const KEPT: usize = 6;

impl SketchEdit {
    /// Rundet auf das Raster, das zum Maßstab passt.
    pub(super) fn step(&self, px: f64) -> impl Fn(f64) -> f64 + use<> {
        let g = if self.opt.grid { nice(px * 5.0) } else { 0.0 };
        move |v| if g > 0.0 { (v / g).round() * g } else { v }
    }
    /// Lage einer berührten Stelle; Punkte und Linien können sich seitdem bewegt haben.
    pub(super) fn touch_at(&self, to: &To, q: V2) -> V2 {
        match to {
            To::Point(i) => self.sk.points.get(i).copied().unwrap_or(q),
            To::Mid(i) => self.sk.line(*i).map_or(q, |(a, b)| lerp2(a, b, 0.5)),
            _ => q,
        }
    }
    /// Merkt sich eine Stelle, über der der Zeiger eingerastet ist.
    pub(super) fn touched(&mut self, s: &Snap) {
        if matches!(s.to, To::Free) || self.touch.last().is_some_and(|t| t.0 == s.to) && !matches!(s.to, To::Curve(_)) {
            return;
        }
        // Auf einer Kurve zählen nur die Stellen, an denen der Rand einrastet.
        if let To::Curve(c) = s.to {
            let quarter = |(m, r): (V2, f64)| (0..4).any(|i| dist2(polar(m, r, f64::from(i) * math::PI / 2.0), s.p) < 1e-9);
            if !self.sk.round(c).is_some_and(quarter) {
                return;
            }
        }
        self.touch.retain(|t| t.0 != s.to && dist2(t.1, s.p) > 1e-9);
        self.touch.push((s.to, s.p));
        if self.touch.len() > KEPT {
            self.touch.remove(0);
        }
    }
    /// Geraden, die an einer Stelle enden, mit ihrer Richtung nach außen.
    fn rays(&self, q: V2) -> Vec<V2> {
        self.sk.curves.keys().filter_map(|i| self.sk.line(*i)).filter_map(|(a, b)| if dist2(b, q) < 1e-9 { Some((a, b)) } else if dist2(a, q) < 1e-9 { Some((b, a)) } else { None }).map(|(a, b)| unit2(sub2(b, a))).collect()
    }
    /// Richtet eine freie Stelle an vorhandenen Punkten und Linien aus.
    pub(super) fn guide(&self, px: f64, raw: V2, mut s: Snap, skip: &[Id], from: Option<V2>) -> Snap {
        if !self.opt.guides {
            return s;
        }
        let near = px * 6.0;
        let r = self.step(px);
        // Rechtwinklig oder in Verlängerung zur Linie, an der es weitergeht.
        if let (Some(f), CadCmd::DrawLine, None, false) = (from, self.tool, s.flat, self.bend) {
            let q = self.pts.last().and_then(|p| if let To::Point(i) = p.to { Some(i) } else { None });
            if let Some((i, dir)) = q.and_then(|q| self.sk.ending(q).and_then(|i| Some((i, self.sk.heading(i, q)?)))) {
                let d = sub2(raw, f);
                let (along, off) = (dot2(d, dir), cross2(dir, d));
                if along.abs() < near && off.abs() > near * 2.0 && self.sk.line(i).is_some() {
                    return Snap { p: add2(f, mul2(perp(dir), r(off))), dir: Some((i, false)), ..s };
                }
                if off.abs() < near && along > near * 2.0 {
                    return Snap { p: add2(f, mul2(dir, r(along))), dir: Some((i, true)), ..s };
                }
            }
        }
        let start = |p: V2| from.is_some_and(|f| dist2(f, p) < 1e-9);
        // Zuerst zählen berührte Stellen, dann Punkte, dann die Mitten der Linien.
        let warm: Vec<V2> = self.touch.iter().rev().filter(|t| !matches!(t.0, To::Point(i) | To::Mid(i) | To::Curve(i) if skip.contains(&i))).map(|t| self.touch_at(&t.0, t.1)).filter(|p| !start(*p)).collect();
        let points = self.sk.points.iter().filter(|(i, _)| !skip.contains(i)).map(|x| *x.1);
        let mids = self.sk.curves.iter().filter(|(i, c)| !skip.contains(i) && !c.aux).filter_map(|(i, _)| self.sk.line(*i)).map(|(a, b)| lerp2(a, b, 0.5));
        let mut best: [(f64, Option<V2>); 2] = [(f64::INFINITY, None); 2];
        for (reach, bias, list) in [(near * 1.5, 0.0, warm.clone()), (near, near * 2.0, points.collect::<Vec<_>>()), (near * 0.7, near * 4.0, mids.collect())] {
            for p in list.into_iter().filter(|p| !start(*p)) {
                for k in 0..2 {
                    let d = (p[k] - raw[k]).abs();
                    if d < reach && d + bias < best[k].0 - 1e-9 {
                        best[k] = (d + bias, Some(p));
                    }
                }
            }
        }
        for k in 0..2 {
            // Waagerecht und senkrecht zum letzten Punkt geht vor.
            let held = s.flat.is_some_and(|h| h == (k == 1));
            if let (Some(p), false) = (best[k].1, held) {
                s.p[k] = p[k];
                s.guide[k] = Some(p);
            }
        }
        // Verlängerung und Lot der Linien an berührten Punkten. Waagerechte und senkrechte deckt die Ausrichtung schon ab.
        let mut line: Option<(f64, V2, V2)> = None;
        for q in &warm {
            for d in self.rays(*q).into_iter().flat_map(|d| [d, perp(d)]).filter(|d| d[0].abs() > 1e-6 && d[1].abs() > 1e-6) {
                let v = sub2(raw, *q);
                let (along, off) = (dot2(v, d), cross2(d, v).abs());
                if off < near && along.abs() > near * 2.0 && line.is_none_or(|l| off < l.0) {
                    line = Some((off, *q, d));
                }
            }
        }
        if let Some((_, q, d)) = line {
            // Trifft die Verlängerung auf eine andere Hilfslinie, gilt der Schnittpunkt.
            let fixed = |k: usize| s.guide[k].map(|g| g[k]).or_else(|| s.flat.filter(|h| *h == (k == 1)).and(from).map(|f| f[k]));
            let cross = (0..2).filter_map(|k| Some((k, fixed(k)?))).map(|(k, v)| (k, add2(q, mul2(d, (v - q[k]) / d[k])))).filter(|(_, p)| dist2(*p, raw) < near * 1.6).min_by(|a, b| dist2(a.1, raw).total_cmp(&dist2(b.1, raw)));
            s.ray = Some(q);
            match cross {
                Some((k, p)) => {
                    s.p = p;
                    s.guide[1 - k] = None;
                    s.flat = s.flat.filter(|h| *h == (k == 1));
                }
                None => {
                    s.p = add2(q, mul2(d, r(dot2(sub2(raw, q), d))));
                    (s.guide, s.flat) = ([None; 2], None);
                }
            }
        }
        s
    }
}
