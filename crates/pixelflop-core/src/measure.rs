//! Messen: Fläche, Umfang und Grauwerte einer Auswahl, Strecken und Zählungen, dazu das Protokoll als Tabelle.

use crate::buffer::{Mask, PixelBuf};
use crate::document::{Document, Measured, Scale};

/// Umfang des ausgewählten Bereichs in Pixeln; schräge Ränder zählen als Schräge, nicht als Treppe.
pub fn perimeter(m: &Mask) -> f32 {
    let b = m.bounds();
    let on = |x: i32, y: i32| m.rect().contains(x, y) && m.get(x, y) >= 128;
    let mut sum = 0.0;
    for y in b.y0 - 1..b.y1 {
        for x in b.x0 - 1..b.x1 {
            let c = [on(x, y), on(x + 1, y), on(x + 1, y + 1), on(x, y + 1)];
            sum += match c.iter().filter(|v| **v).count() {
                1 | 3 => std::f32::consts::FRAC_1_SQRT_2,
                2 if c[0] == c[2] => 2.0 * std::f32::consts::FRAC_1_SQRT_2,
                2 => 1.0,
                _ => 0.0,
            };
        }
    }
    sum
}
/// Kleinster, mittlerer und größter Grauwert unter der Maske. `p` deckt genau `m.bounds()` ab.
fn grays(p: &PixelBuf, m: &Mask) -> Option<[f32; 3]> {
    let b = m.bounds();
    let (mut lo, mut hi, mut sum, mut n) = (255f32, 0f32, 0f64, 0u64);
    for y in 0..p.h as i32 {
        for x in 0..p.w as i32 {
            let c = p.get(x, y);
            if c[3] > 0 && m.get(b.x0 + x, b.y0 + y) >= 128 {
                let v = 0.2126 * c[0] as f32 + 0.7152 * c[1] as f32 + 0.0722 * c[2] as f32;
                (lo, hi, sum, n) = (lo.min(v), hi.max(v), sum + v as f64, n + 1);
            }
        }
    }
    (n > 0).then_some([lo, (sum / n as f64) as f32, hi])
}

impl Document {
    fn unit(&self) -> (f32, String) {
        self.scale.as_ref().map_or((1.0, "px".into()), |s: &Scale| (s.per_px(), s.unit.clone()))
    }
    /// Misst die Auswahl. `seen` ist das sichtbare Bild im Rahmen der Auswahl.
    pub fn measure_selection(&self, seen: &PixelBuf, name: String) -> Option<Measured> {
        let m = self.selection.as_ref()?;
        let (k, unit) = self.unit();
        let b = m.bounds();
        let area = m.data.iter().filter(|v| **v >= 128).count() as f32;
        (area > 0.0).then(|| Measured { name, count: 1, area: Some(area * k * k), perimeter: Some(perimeter(m) * k), w: b.w() as f32 * k, h: b.h() as f32 * k, gray: grays(seen, m), unit, ..Default::default() })
    }
    pub fn measure_line(&self, a: [f32; 2], b: [f32; 2], name: String) -> Measured {
        let (k, unit) = self.unit();
        let d = [b[0] - a[0], b[1] - a[1]];
        Measured { name, count: 1, length: Some(d[0].hypot(d[1]) * k), angle: Some((-d[1]).atan2(d[0]).to_degrees() + 0.0), w: d[0].abs() * k, h: d[1].abs() * k, unit, ..Default::default() }
    }
    /// Protokoll als CSV mit Semikolon, wie es Tabellenprogramme im deutschen Raum erwarten.
    pub fn measured_csv(&self, head: &[&str]) -> String {
        let f = |v: Option<f32>| v.map_or(String::new(), |v| format!("{v:.3}"));
        let mut s = head.join(";") + "\n";
        for m in &self.measured {
            let g = m.gray.map_or([None; 3], |g| g.map(Some));
            let name = format!("\"{}\"", m.name.replace('"', "\"\""));
            s += &[name, m.count.to_string(), f(m.length), f(m.angle), f(m.area), f(m.perimeter), f(Some(m.w)), f(Some(m.h)), f(g[0]), f(g[1]), f(g[2]), m.unit.clone()].join(";");
            s.push('\n');
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    #[test]
    fn areas_and_outlines_follow_the_scale() {
        let mut d = Document::new(200, 200, 72.0, Some([255; 4]), "a");
        d.selection = Some(Arc::new(crate::selection::ellipse(200, 200, 50.0, 50.0, 150.0, 150.0)));
        d.scale = Some(Scale { px: 10.0, length: 1.0, unit: "mm".into() });
        let seen = PixelBuf::filled(100, 100, [100, 100, 100, 255]);
        let m = d.measure_selection(&seen, "Kreis".into()).unwrap();
        assert!((m.area.unwrap() - 78.54).abs() < 0.8 && (m.perimeter.unwrap() - 31.4).abs() < 2.0, "{m:?}");
        assert!((m.gray.unwrap()[1] - 100.0).abs() < 0.1 && m.unit == "mm");
        let l = d.measure_line([0.0, 0.0], [30.0, -40.0], "Strecke".into());
        assert!((l.length.unwrap() - 5.0).abs() < 1e-4 && (l.angle.unwrap() - 53.13).abs() < 0.01);
        d.measured = vec![m, l];
        assert_eq!(d.measured_csv(&["a"]).lines().count(), 3);
    }
}
