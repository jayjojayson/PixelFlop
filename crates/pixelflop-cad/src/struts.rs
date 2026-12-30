//! Gerüst aus Kanten: Aus jeder Kante eines Körpers wird ein runder Stab, an den Ecken sitzen Kugeln.

use crate::Error;
use crate::make::{Loop, Region, Trace, sweep_along};
use crate::math::*;
use crate::solid::{Name, Solid, unite_many};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;
use std::sync::Arc;

/// Mehr Stäbe ergeben kein Gerüst mehr, sondern nur noch Rechenzeit.
const MOST: usize = 3000;

/// Wege der Stäbe: die sichtbaren Kanten oder mit `mesh` jede Kante des Netzes, an der es abknickt.
fn paths(s: &Solid, mesh: bool) -> Vec<(Vec<u32>, bool)> {
    if !mesh {
        return s.edges().iter().filter(|e| !e.smooth).map(|e| (e.pts.clone(), e.closed)).collect();
    }
    let mut at: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for (i, t) in s.tris.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            at.entry((a.min(b), a.max(b))).or_default().push(i);
        }
    }
    at.into_iter().filter(|(_, t)| !matches!(t[..], [a, b] if dot(s.tri_normal(a), s.tri_normal(b)) > 0.999_99)).map(|((a, b), _)| (vec![a, b], false)).collect()
}

/// Baut das Gerüst mit Stäben vom Durchmesser `d`.
pub fn struts(s: &Solid, d: f64, mesh: bool, feat: u32) -> Result<Solid, Error> {
    if !(d.is_finite() && d > 1e-3) {
        return Err(Error::Size);
    }
    let list = paths(s, mesh);
    if list.is_empty() {
        return Err(Error::NoRods);
    }
    if list.len() > MOST {
        return Err(Error::ManyRods);
    }
    // Viele Stäbe dürfen gröber sein.
    let n = if list.len() > 300 { 10 } else { 20 };
    let ring = |r: f64| Loop { pts: (0..n).map(|i| polar([0.0; 2], r, TAU * i as f64 / n as f64)).collect(), src: vec![(0, Trace::Arc { c: [0.0; 2], r }); n] };
    let named = |x: Solid, i: usize| Arc::new(x.mapped(&Map::shift([0.0; 3]), |n| Name { copy: i as u32, ..n }));
    let (mut all, mut ends) = (vec![], BTreeSet::new());
    for (i, (p, closed)) in list.iter().enumerate() {
        let path: Vec<(V3, u32)> = p.iter().map(|v| (s.verts[*v as usize], 0)).collect();
        if path.windows(2).all(|w| dist(w[0].0, w[1].0) < 1e-6) {
            continue;
        }
        // Bei geschlossenen Kanten steht der Querschnitt mitten im ersten Stück senkrecht auf ihm.
        let f = Frame::on(path[0].0, sub(path[1].0, path[0].0));
        all.push(named(sweep_along(&Region::new(ring(d / 2.0), vec![]), &f, &path, *closed, 0.0, feat)?, i));
        if !closed {
            ends.extend([p[0], p[p.len() - 1]]);
        }
    }
    for (i, v) in ends.into_iter().enumerate() {
        // Etwas größer als der Stab, damit an jeder Ecke eine saubere Kugel sitzt.
        let c = s.verts[v as usize];
        let (r, m) = (d / 2.0 * 1.02, n / 2);
        let l: Vec<V2> = (0..=m).map(|k| polar([0.0; 2], r, TAU * (k as f64 / m as f64 / 2.0 - 0.25))).map(|p| [if p[0].abs() < 1e-9 { 0.0 } else { p[0] }, p[1]]).collect();
        let f = Frame { o: c, x: [1.0, 0.0, 0.0], y: [0.0, 0.0, 1.0] };
        all.push(named(crate::make::revolve(&Region::new(Loop { src: (0..=m).map(|k| if k < m { (0, Trace::Arc { c: [0.0; 2], r }) } else { (1, Trace::Line) }).collect(), pts: l }, vec![]), &f, [0.0; 2], [0.0, 1.0], 0.0, 360.0, feat)?, list.len() + i));
    }
    unite_many(&all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Design;

    fn build(shape: &str, more: &str) -> Result<Solid, Error> {
        let mut d = Design::default();
        d.add("x", serde_json::from_str(&format!(r#"{{"type":"primitive",{shape}}}"#)).unwrap())?;
        d.add("x", serde_json::from_str(&format!(r#"{{"type":"struts"{more}}}"#)).unwrap())?;
        let st = d.state();
        assert_eq!(st.bodies.len(), 1);
        Ok((*st.bodies[0].solid).clone())
    }

    #[test]
    fn a_box_becomes_twelve_rods() {
        let s = build(r#""shape":"box","size":[40,30,20]"#, r#","d":2"#).unwrap();
        s.check().unwrap();
        assert_eq!(s.parts(), 1);
        // Zwölf Stäbe, zusammen 360 mm lang, an den Ecken überlappen sie sich.
        let v = s.mass().volume;
        let rods = 360.0 * std::f64::consts::PI;
        assert!(v > rods * 0.94 && v < rods, "{v}");
        let b = s.bounds().size();
        assert!((b[0] - 42.0).abs() < 0.1 && (b[2] - 22.0).abs() < 0.1, "{b:?}");
        // Dasselbe Ergebnis über das Netz: Diagonalen in ebenen Flächen zählen nicht.
        let m = build(r#""shape":"box","size":[40,30,20]"#, r#","d":2,"mesh":true"#).unwrap();
        assert!((m.mass().volume - v).abs() < 1e-3);
    }
    #[test]
    fn round_edges_and_balls() {
        let s = build(r#""shape":"cylinder","size":[40,30,0]"#, r#","d":3"#).unwrap();
        s.check().unwrap();
        assert_eq!(s.parts(), 2, "zwei Ringe");
        assert!(matches!(build(r#""shape":"sphere","size":[30,0,0]"#, ""), Err(Error::NoRods)));
        assert!(matches!(build(r#""shape":"box","size":[40,30,20]"#, r#","d":0"#), Err(Error::Size)));
        let s = build(r#""shape":"prism","size":[9,40,30]"#, r#","mesh":true"#).unwrap();
        assert!(s.check().is_ok() && s.parts() == 1);
        // Eine feine Kugel hat zu viele Kanten, mit weniger Dreiecken geht es.
        assert!(matches!(build(r#""shape":"sphere","size":[30,0,0]"#, r#","d":0.6,"mesh":true"#), Err(Error::ManyRods)));
        let l: Vec<V2> = (0..=6).map(|k| polar([0.0; 2], 15.0, TAU * (k as f64 / 12.0 - 0.25))).map(|p| [p[0].max(0.0), p[1]]).collect();
        let f = Frame { o: [0.0; 3], x: [1.0, 0.0, 0.0], y: [0.0, 0.0, 1.0] };
        let ball = crate::make::revolve(&Region::new(Loop::polygon(l), vec![]), &f, [0.0; 2], [0.0, 1.0], 0.0, 360.0, 1).unwrap();
        let s = struts(&ball, 0.6, true, 2).unwrap();
        assert!(s.check().is_ok() && s.parts() == 1);
    }
}
