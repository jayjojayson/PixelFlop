// Holz und Spuren der Bearbeitung auf Metall, für die Ansicht und für gerenderte Bilder.

fn rnd(x: i32, y: i32, z: i32) -> f32 {
    var h = u32(x) * 374761393u + u32(y) * 668265263u + u32(z) * 2246822519u;
    h = (h ^ (h >> 13u)) * 1274126177u;
    h = (h ^ (h >> 16u)) * 2654435769u;
    return f32((h >> 12u) & 0xffffu) / 65535.0;
}
/// Weiches Rauschen im Raum, -1 bis 1.
fn noise(x: f32, y: f32, z: f32) -> f32 {
    let p = vec3f(x, y, z);
    let f = floor(p);
    let t = p - f;
    let s = t * t * (3.0 - 2.0 * t);
    let i = vec3i(f);
    let a = mix(rnd(i.x, i.y, i.z), rnd(i.x + 1, i.y, i.z), s.x);
    let b = mix(rnd(i.x, i.y + 1, i.z), rnd(i.x + 1, i.y + 1, i.z), s.x);
    let c = mix(rnd(i.x, i.y, i.z + 1), rnd(i.x + 1, i.y, i.z + 1), s.x);
    let d = mix(rnd(i.x, i.y + 1, i.z + 1), rnd(i.x + 1, i.y + 1, i.z + 1), s.x);
    return mix(mix(a, b, s.y), mix(c, d, s.y), s.z) * 2.0 - 1.0;
}
fn keep(step: f32, size: f32) -> f32 {
    return 1.0 - smoothstep(0.3, 0.9, step / size);
}
/// Holz mit Jahresringen, dieselbe Rechnung wie in `timber.rs`. Kopf: 0, Faserrichtung, Farbe, Maßstab.
fn timber(at: vec3f, n: vec3f, along: u32, base: vec3f, step: f32) -> vec3f {
    let x = at[along];
    let y = at[(along + 1u) % 3u];
    let z = at[(along + 2u) % 3u];
    let u = y + 24.0 + 20.0 * noise(x / 310.0, 3.5, 7.5) + 4.0 * noise(x / 120.0, y / 45.0, z / 45.0);
    let w = z + 66.0 + 34.0 * noise(x / 270.0, 11.5, 2.5) + 5.0 * noise(x / 95.0, y / 38.0 + 9.0, z / 38.0);
    let r = sqrt(u * u + w * w) + 0.7 * noise(x / 42.0, y / 9.0, z / 9.0);
    let g = r / 4.2 + 0.8 * noise(r / 19.0, 0.5, 5.5);
    let ring = floor(g);
    let f = g - ring;
    let strong = 0.4 + 0.6 * rnd(i32(ring), 17, 5);
    let sharp = f * f * f * (1.0 - smoothstep(min(1.0 - step / 4.2, 0.9), 1.0, f)) * strong;
    let late = 0.14 + (sharp - 0.14) * keep(step, 4.2);
    let fiber = 0.6 * noise(x / 60.0, y / 1.3, z / 1.3) * keep(step, 1.3) + 0.5 * noise(x / 24.0, y / 0.5, z / 0.5) * keep(step, 0.5);
    let pore = 0.07 + (smoothstep(0.35, 0.75, noise(x / 8.0, y / 0.6, z / 0.6)) * (1.0 - 0.6 * f) - 0.07) * keep(step, 0.6);
    let cloud = noise(x / 180.0, y / 26.0, z / 26.0);
    let k = clamp(0.24 + 0.85 * late + 0.10 * fiber + 0.10 * cloud, 0.0, 1.0);
    let end = smoothstep(0.55, 0.95, abs(n[along]));
    let tone = (1.0 - 0.3 * pore) * (1.0 - 0.2 * end);
    return clamp(base * mix(vec3f(1.17, 1.16, 1.13), vec3f(0.60, 0.47, 0.36), k) * tone, vec3f(0.0), vec3f(1.0));
}
fn groove(t: f32, step: f32) -> f32 {
    return 0.6 * noise(t / 0.8, 0.5, 3.5) * keep(step, 0.8) + 0.5 * noise(t / 0.3, 0.5, 8.5) * keep(step, 0.3);
}
/// Spuren der Bearbeitung auf Metall, wie `Timber::traced`: 1 Drehrillen, 2 Sonnenschliff.
fn traced(at: vec3f, n: vec3f, along: u32, kind: u32, base: vec3f, step: f32) -> vec3f {
    let x = at[along];
    let p = vec2f(at[(along + 1u) % 3u], at[(along + 2u) % 3u]);
    let end = n[along] * n[along];
    let r = length(p);
    let d = select(vec2f(1.0, 0.0), p / max(r, 1e-4), r > 1e-4);
    let beam = (d.x * d.x - d.y * d.y) * end;
    var k = 0.0;
    if kind == 1u {
        k = 0.88 + 0.16 * (groove(r, step) * end + groove(x, step) * (1.0 - end)) + 0.09 * beam;
    } else {
        let fine = noise(d.x * 38.0, d.y * 38.0, 2.5) * keep(step, max(r, 1e-6) / 38.0);
        let wide = noise(d.x * 13.0, d.y * 13.0, 6.5) * keep(step, max(r, 1e-6) / 13.0);
        k = 0.86 + 0.13 * fine + 0.09 * wide + 0.07 * noise(d.x * 2.2, d.y * 2.2, 4.5) * end + 0.1 * beam;
    }
    return clamp(base * k, vec3f(0.0), vec3f(1.0));
}
