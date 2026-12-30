//! Körper verformen: biegen, verdrehen, verjüngen und strecken entlang einer Achse.

use crate::Error;
use crate::math::*;
use crate::solid::{Builder, Face, Solid, Surf};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f64::consts::PI;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Warp {
    #[default]
    Bend,
    Twist,
    Taper,
    Stretch,
}
/// Bereich entlang der Achse und das Maß der Verformung.
#[derive(Clone, Copy, Debug)]
pub struct Zone {
    /// Punkt auf der Mittellinie, Richtung der Achse und Richtung, in die gebogen wird.
    pub o: V3,
    pub a: V3,
    pub d: V3,
    /// Anfang und Ende entlang der Achse, gemessen ab `o`.
    pub from: f64,
    pub to: f64,
    /// Grad beim Biegen und Verdrehen, Prozent am Ende beim Verjüngen, zusätzliche Millimeter beim Strecken.
    pub v: f64,
    /// Beim Strecken in der Mitte schlanker werden.
    pub slim: bool,
}
/// Richtung quer zur Achse, um `turn` Grad um sie gedreht.
pub fn side(a: V3, turn: f64) -> V3 {
    let h = if a[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    spin(unit(sub(h, mul(a, dot(h, a)))), a, turn.to_radians())
}
impl Zone {
    /// Abstand für den Griff beim Verjüngen.
    pub fn r(&self) -> f64 {
        (self.to - self.from) * 0.3
    }
    fn deep(&self, p: V3) -> f64 {
        dot(sub(p, self.o), self.a)
    }
    /// Höhen, an denen das Netz geteilt wird, damit die Form rund genug wird.
    fn cuts(&self, how: Warp) -> Vec<f64> {
        let n = match how {
            Warp::Bend | Warp::Twist => (self.v.abs() / 4.0).ceil().clamp(1.0, 720.0) as usize,
            Warp::Taper => 24,
            Warp::Stretch => if self.slim { 48 } else { 1 },
        };
        (0..=n).map(|i| self.from + (self.to - self.from) * i as f64 / n as f64).collect()
    }
    fn map(&self, how: Warp, p: V3) -> V3 {
        let l = self.to - self.from;
        let h = self.deep(p);
        let t = (h - self.from).clamp(0.0, l);
        let axis = mad(self.o, self.a, h);
        let off = sub(p, axis);
        let k = t / l;
        match how {
            Warp::Twist => add(axis, spin(off, self.a, self.v.to_radians() * k)),
            Warp::Taper => add(axis, mul(off, 1.0 + (self.v / 100.0 - 1.0) * k)),
            Warp::Stretch => {
                // Gleicher Rauminhalt wie vorher ergäbe 1/√Faktor; am Anfang und Ende bleibt der Querschnitt.
                let s = if self.slim { 1.0 + ((l / (l + self.v)).sqrt() - 1.0) * (PI * k).sin().powi(2) } else { 1.0 };
                add(mad(axis, self.a, self.v * k), mul(off, s))
            }
            Warp::Bend => {
                let w = self.v.to_radians();
                if w.abs() < 1e-9 {
                    return p;
                }
                let r = l / w;
                let u = dot(off, self.d);
                let (s, c) = (w * k).sin_cos();
                // Der Querschnitt dreht sich mit, was hinter dem Bereich liegt, läuft gerade weiter.
                let past = h - self.from - t;
                let q = sub(off, mul(self.d, u));
                let (x, z) = (r - (r - u) * c + past * s, self.from + (r - u) * s + past * c);
                add(add(self.o, q), add(mul(self.d, x), mul(self.a, z)))
            }
        }
    }
}

/// Teilt alle Dreiecke an Ebenen quer zur Achse. Nachbarn bekommen dieselben neuen Ecken.
fn slice(s: &Solid, z: &Zone, cuts: &[f64]) -> (Vec<V3>, Vec<[u32; 3]>, Vec<u32>) {
    let eps = (z.to - z.from).abs() * 1e-9 + 1e-9;
    let h: Vec<f64> = s.verts.iter().map(|p| z.deep(*p)).collect();
    let mut verts = s.verts.clone();
    let mut made: HashMap<(u32, u32, usize), u32> = HashMap::new();
    let (mut tris, mut of) = (Vec::with_capacity(s.tris.len() * 2), Vec::with_capacity(s.tris.len() * 2));
    for (t, f) in s.tris.iter().zip(&s.of) {
        let (lo, hi) = t.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |m, v| (m.0.min(h[*v as usize]), m.1.max(h[*v as usize])));
        // Ecke, ihre Höhe und die Kante des Dreiecks, auf der es zur nächsten Ecke geht.
        let mut poly: Vec<(u32, f64, Option<(u32, u32)>)> = (0..3).map(|i| (t[i], h[t[i] as usize], Some((t[i].min(t[(i + 1) % 3]), t[i].max(t[(i + 1) % 3]))))).collect();
        let mut out = |p: &[(u32, f64, Option<(u32, u32)>)]| {
            for i in 1..p.len().max(1) - 1 {
                let q = [p[0].0, p[i].0, p[i + 1].0];
                if q[0] != q[1] && q[1] != q[2] && q[0] != q[2] {
                    tris.push(q);
                    of.push(*f);
                }
            }
        };
        let first = cuts.partition_point(|c| *c <= lo + eps);
        for (n, c) in cuts.iter().enumerate().skip(first).take_while(|c| *c.1 < hi - eps) {
            let (mut low, mut high) = (vec![], vec![]);
            for i in 0..poly.len() {
                let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                let (sa, sb) = (a.1 - c, b.1 - c);
                if sa <= eps {
                    low.push(a);
                }
                if sa >= -eps {
                    high.push(a);
                }
                if let (true, Some(e)) = (sa.abs() > eps && sb.abs() > eps && (sa < 0.0) != (sb < 0.0), a.2) {
                    let v = *made.entry((e.0, e.1, n)).or_insert_with(|| {
                        let (p, q) = (e.0 as usize, e.1 as usize);
                        verts.push(lerp(s.verts[p], s.verts[q], (c - h[p]) / (h[q] - h[p])));
                        verts.len() as u32 - 1
                    });
                    low.push((v, *c, a.2));
                    high.push((v, *c, a.2));
                }
            }
            out(&low);
            poly = high;
        }
        out(&poly);
    }
    (verts, tris, of)
}

/// Verformt einen Körper. Alle Flächen behalten ihre Namen, damit spätere Schritte sie wiederfinden.
pub fn warp(s: &Solid, how: Warp, z: &Zone) -> Result<Solid, Error> {
    let l = z.to - z.from;
    let ok = match how {
        Warp::Bend | Warp::Twist => z.v.abs() <= 3600.0,
        Warp::Taper => (1.0..=10_000.0).contains(&z.v),
        Warp::Stretch => l + z.v > l * 0.02,
    };
    if !(ok && l > 1e-6 && z.v.is_finite()) {
        return Err(Error::Size);
    }
    if how == Warp::Bend && z.v.abs() > 1e-9 {
        // Auf der Innenseite muss noch Platz sein.
        let r = l / z.v.to_radians();
        let near = |p: &V3| (-1e-6..=l + 1e-6).contains(&(z.deep(*p) - z.from));
        // Lange Kanten reichen durch den Bereich, ohne eine Ecke darin zu haben, deshalb zählen im Zweifel alle.
        let any = s.verts.iter().any(near);
        let u = s.verts.iter().filter(|p| !any || near(p)).map(|p| dot(sub(*p, z.o), z.d) * r.signum()).fold(f64::NEG_INFINITY, f64::max);
        if u > r.abs() * 0.98 || z.v.abs() > 360.0 {
            return Err(Error::PathBend);
        }
    }
    let mut raw = s.clone();
    if how == Warp::Twist && z.v != 0.0 {
        // Verdrehte Seiten sind in beiden Richtungen gewölbt, breite Flächen brauchen deshalb auch Teilungen quer dazu.
        for a in [z.d, cross(z.a, z.d)] {
            let (lo, hi) = raw.verts.iter().map(|p| dot(sub(*p, z.o), a)).fold((f64::INFINITY, f64::NEG_INFINITY), |m, h| (m.0.min(h), m.1.max(h)));
            let (cuts, y): (Vec<f64>, _) = ((1..8).map(|i| lo + (hi - lo) * f64::from(i) / 8.0).collect(), Zone { a, from: lo, to: hi, ..*z });
            let mut b = Builder::default();
            (b.verts, b.tris, b.of) = slice(&raw, &y, &cuts);
            b.faces = s.faces.clone();
            raw = b.raw();
        }
    }
    let (verts, tris, of) = slice(&raw, z, &z.cuts(how));
    let verts: Vec<V3> = verts.into_iter().map(|p| z.map(how, p)).collect();
    // Was eben bleibt, bleibt eine Ebene; alles andere ist frei geformt.
    let mut flat: Vec<Option<Surf>> = vec![None; s.faces.len()];
    let mut free = vec![false; s.faces.len()];
    let size = Bounds::of(verts.iter().copied()).size();
    let tol = len(size) * 1e-7 + 1e-9;
    for (t, f) in tris.iter().zip(&of) {
        let f = *f as usize;
        let [a, b, c] = t.map(|v| verts[v as usize]);
        let n = cross(sub(b, a), sub(c, a));
        match flat[f] {
            _ if len(n) < 1e-12 => {}
            None => flat[f] = Some(Surf::plane(a, n)),
            Some(Surf::Plane { n, d }) => free[f] |= [a, b, c].iter().any(|p| (dot(n, *p) - d).abs() > tol),
            _ => {}
        }
    }
    let faces = s.faces.iter().enumerate().map(|(i, f)| Face { surf: if free[i] { Surf::Free } else { flat[i].unwrap_or(Surf::Free) }, patch: None, ..f.clone() }).collect();
    let mut b = Builder::default();
    (b.verts, b.tris, b.of, b.faces) = (verts, tris, of, faces);
    if s.is_open() { Ok(b.raw()) } else { b.done() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Design, Kind};

    fn bar(how: &str, v: f64, more: &str) -> Result<Solid, Error> {
        let mut d = Design::default();
        for s in [r#"{"type":"primitive","shape":"box","size":[20,10,100]}"#.to_string(), format!(r#"{{"type":"warp","how":"{how}","v":{v}{more}}}"#)] {
            let k: Kind = serde_json::from_str(&s).unwrap();
            d.add("x", k)?;
        }
        Ok((*d.state().bodies[0].solid).clone())
    }
    fn near(a: f64, b: f64, t: f64) {
        assert!((a - b).abs() < t, "{a} statt {b}");
    }

    #[test]
    fn each_way_gives_the_expected_shape() {
        // Verdrehen und Biegen um die Mittellinie ändern den Rauminhalt nicht.
        let s = bar("twist", 90.0, "").unwrap();
        near(s.mass().volume, 20_000.0, 60.0);
        near(s.bounds().size()[2], 100.0, 1e-6);
        let top = s.verts.iter().filter(|p| p[2] > 99.999).fold(0.0f64, |m, p| m.max(p[1]));
        near(top, 10.0, 1e-6);
        let s = bar("bend", 90.0, "").unwrap();
        near(s.mass().volume, 20_000.0, 60.0);
        // Die Mittellinie wird ein Viertelkreis von 100 mm Länge.
        let r = 200.0 / PI;
        near(s.bounds().max[0], r, 0.01);
        near(s.bounds().max[2], r + 10.0, 0.1);
        let s = bar("bend", -90.0, "").unwrap();
        near(s.bounds().min[0], -r, 0.01);
        // Pyramidenstumpf: h/3 · (A + B + √AB)
        let s = bar("taper", 50.0, "").unwrap();
        near(s.mass().volume, 100.0 / 3.0 * (200.0 + 50.0 + 100.0), 1e-3);
        assert!(s.faces.iter().all(|f| matches!(f.surf, Surf::Plane { .. })), "gerade Seiten bleiben eben");
        let s = bar("stretch", 50.0, "").unwrap();
        near(s.mass().volume, 30_000.0, 1e-3);
        let s = bar("stretch", 50.0, r#","slim":true"#).unwrap();
        assert!(s.mass().volume < 28_000.0);
        near(s.bounds().size()[0], 20.0, 1e-6);
    }

    #[test]
    fn a_zone_leaves_the_rest_straight() {
        let s = bar("bend", 90.0, r#","from":40,"to":60"#).unwrap();
        near(s.mass().volume, 20_000.0, 30.0);
        // 40 mm gerade, dann der Bogen mit 20 mm Länge, dann 40 mm quer weiter.
        near(s.bounds().max[0], 40.0 / PI + 40.0, 0.01);
        near(s.bounds().max[2], 40.0 + 40.0 / PI + 10.0, 0.05);
        let s = bar("stretch", 30.0, r#","from":30,"to":70"#).unwrap();
        near(s.mass().volume, 26_000.0, 1e-3);
        assert!(matches!(bar("bend", 340.0, r#","from":49,"to":51"#), Err(Error::PathBend)));
        assert!(matches!(bar("taper", 0.0, ""), Err(Error::Size)));
        assert!(matches!(bar("stretch", -100.0, ""), Err(Error::Size)));
    }

    #[test]
    fn round_and_hollow_bodies_stay_closed() {
        for how in ["bend", "twist", "taper", "stretch"] {
            let mut d = Design::default();
            let n = if how == "taper" { 40 } else { 60 };
            for s in [
                r#"{"type":"primitive","shape":"tube","size":[30,20,80]}"#.to_string(),
                r#"{"type":"primitive","shape":"box","at":[0,0,30],"size":[60,8,8],"op":"cut"}"#.into(),
                format!(r#"{{"type":"warp","how":"{how}","v":{n},"turn":30}}"#),
                // Ein späterer Schritt findet die Fläche noch.
                r#"{"type":"primitive","shape":"box","at":[0,0,-5],"size":[10,60,20],"op":"cut"}"#.into(),
            ] {
                d.add("x", serde_json::from_str(&s).unwrap()).unwrap_or_else(|e| panic!("{how}: {e:?}"));
            }
            let st = d.state();
            assert!(st.bodies.iter().all(|b| b.solid.check().is_ok() && !b.solid.is_open() && b.solid.mass().volume > 1000.0), "{how}");
        }
    }
}
