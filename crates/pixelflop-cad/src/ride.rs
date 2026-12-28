//! Kamerabewegungen für einen gerenderten Film: Drehteller, Kreis um das Modell und Fahrt entlang gespeicherter Kameras.

use crate::light::Lens;
use crate::math::*;
use crate::trace::Shot;
use crate::view::Camera;

/// Punkt nach einer Drehung um die Hochachse durch `mid`.
fn spin(p: V3, mid: V3, a: f64) -> V3 {
    let (s, c) = a.sin_cos();
    let d = sub(p, mid);
    add(mid, [d[0] * c - d[1] * s, d[0] * s + d[1] * c, d[2]])
}
/// Führt nur die Kamera im Kreis um das Modell, `at` von 0 bis 1 ist eine Runde. Modell, Boden und Licht stehen fest.
pub fn orbit(cam: &Camera, mid: V3, at: f64) -> Camera {
    let a = at * 2.0 * PI;
    Camera { yaw: cam.yaw + a, target: spin(cam.target, mid, a), ..*cam }
}
/// Dreht das Modell um seine Hochachse, `at` von 0 bis 1 ist eine Umdrehung. Kamera und Licht bleiben dabei stehen;
/// gerechnet wird andersherum: Beide wandern um das Modell.
pub fn turn(cam: &Camera, shot: &Shot, mid: V3, at: f64) -> (Camera, Shot) {
    let a = at * 2.0 * PI;
    let mut shot = shot.clone();
    shot.sun[0] += a.to_degrees();
    shot.turn += a.to_degrees();
    shot.scene.turn += a.to_degrees() as f32;
    shot.lens.focus = shot.lens.focus.map(|p| spin(p, mid, a));
    for l in &mut shot.lamps {
        l.way[0] += a.to_degrees();
        l.aim = l.aim.map(|p| spin(p, mid, a));
    }
    (orbit(cam, mid, at), shot)
}

/// Vorschlag für eine Fahrt: von links heran, nah vorbei und rechts etwas höher wieder zurück.
pub fn tour(cam: &Camera, mid: V3) -> [Camera; 3] {
    let stop = |at: f64, near: f64, up: f64| {
        let c = orbit(cam, mid, at);
        Camera { span: c.span * near, pitch: (c.pitch + up).clamp(0.12, 1.2), ..c }
    };
    [stop(-0.14, 1.1, 0.0), stop(0.0, 0.78, -0.12), stop(0.14, 1.0, 0.15)]
}

/// Stelle einer weichen Fahrt durch alle Kameras, `at` von 0 bis 1. `round` führt zurück zum Anfang.
pub fn flight(stops: &[(Camera, Lens)], round: bool, at: f64) -> Option<(Camera, Lens)> {
    let n = stops.len();
    let (first, lens) = *stops.first()?;
    if n == 1 {
        return Some((first, lens));
    }
    // Alle Werte einer Kamera als Zahlenreihe; Winkel laufen den kurzen Weg.
    let mut yaw = first.yaw;
    let mut list: Vec<[f64; 11]> = vec![];
    let ring = if round { n + 1 } else { n };
    for i in 0..ring {
        let (c, l) = stops[i % n];
        yaw += (c.yaw - yaw + PI).rem_euclid(2.0 * PI) - PI;
        let f = l.focus.unwrap_or(c.target);
        list.push([c.target[0], c.target[1], c.target[2], yaw, c.pitch, c.span.max(1e-6).ln(), l.mm.max(1.0).ln(), l.blur, f[0], f[1], f[2]]);
    }
    let whole = list[ring - 1][3] - list[0][3];
    let get = |i: isize| -> [f64; 11] {
        let last = ring as isize - 1;
        if round {
            // Im Kreis geht es hinter dem Ende am Anfang weiter.
            let mut v = list[i.rem_euclid(last) as usize];
            v[3] += whole * i.div_euclid(last) as f64;
            return v;
        }
        // Vor dem Anfang und hinter dem Ende geradeaus weiter.
        if i < 0 {
            return std::array::from_fn(|k| 2.0 * list[0][k] - list[1][k]);
        }
        if i > last {
            return std::array::from_fn(|k| 2.0 * list[last as usize][k] - list[last as usize - 1][k]);
        }
        list[i as usize]
    };
    let mut t = at.clamp(0.0, 1.0);
    if !round {
        t = t * t * (3.0 - 2.0 * t);
    }
    let t = t * (ring - 1) as f64;
    let i = (t.floor() as isize).min(ring as isize - 2);
    let u = t - i as f64;
    let (a, b, c, d) = (get(i - 1), get(i), get(i + 1), get(i + 2));
    let v: [f64; 11] = std::array::from_fn(|k| 0.5 * (2.0 * b[k] + (c[k] - a[k]) * u + (2.0 * a[k] - 5.0 * b[k] + 4.0 * c[k] - d[k]) * u * u + (3.0 * b[k] - a[k] - 3.0 * c[k] + d[k]) * u * u * u));
    let cam = Camera { target: [v[0], v[1], v[2]], yaw: v[3], pitch: v[4].clamp(-PI / 2.0, PI / 2.0), span: v[5].exp(), persp: first.persp };
    Some((cam, Lens { mm: v[6].exp(), blur: v[7].clamp(0.0, 1.0), focus: Some([v[8], v[9], v[10]]) }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::light::Lamp;

    #[test]
    fn a_flight_passes_every_camera() {
        let cam = |yaw: f64, span: f64| Camera { yaw, span, ..Default::default() };
        // Der kurze Weg von 170° nach −170° führt über 180°.
        let s = [(cam(170f64.to_radians(), 100.0), Lens::default()), (cam(-170f64.to_radians(), 50.0), Lens { mm: 85.0, ..Default::default() }), (cam(-150f64.to_radians(), 80.0), Lens::default())];
        let at = |r, t| flight(&s, r, t).unwrap();
        assert!((at(false, 0.0).0.span - 100.0).abs() < 1e-9 && (at(false, 1.0).0.span - 80.0).abs() < 1e-6);
        let m = at(false, 0.5);
        assert!((m.0.span - 50.0).abs() < 1e-6 && (m.1.mm - 85.0).abs() < 1e-6);
        assert!((m.0.yaw - 190f64.to_radians()).abs() < 1e-9);
        let (a, b) = (at(true, 0.0).0, at(true, 1.0).0);
        assert!((a.span - b.span).abs() < 1e-6 && (a.yaw - b.yaw).sin().abs() < 1e-6);
        assert!(flight(&[], false, 0.0).is_none());
    }
    #[test]
    fn an_orbit_keeps_distance_and_comes_back() {
        let c = Camera { target: [10.0, 0.0, 5.0], ..Default::default() };
        let q = orbit(&c, [0.0; 3], 0.25);
        assert!((q.yaw - c.yaw - PI / 2.0).abs() < 1e-12 && len(sub(q.target, [0.0, 10.0, 5.0])) < 1e-9);
        assert!((q.pitch, q.span) == (c.pitch, c.span));
        assert!(len(sub(orbit(&c, [0.0; 3], 1.0).target, c.target)) < 1e-9);
    }
    #[test]
    fn the_turntable_carries_camera_and_light() {
        let shot = Shot { lamps: vec![Lamp { aim: Some([10.0, 0.0, 0.0]), ..Default::default() }], ..Default::default() };
        let (c, s) = turn(&Camera::default(), &shot, [0.0; 3], 0.25);
        assert!((c.yaw - Camera::default().yaw - PI / 2.0).abs() < 1e-12);
        assert!((s.sun[0] - shot.sun[0] - 90.0).abs() < 1e-9 && (s.turn - 90.0).abs() < 1e-9);
        assert!(len(sub(s.lamps[0].aim.unwrap(), [0.0, 10.0, 0.0])) < 1e-9);
    }
}
