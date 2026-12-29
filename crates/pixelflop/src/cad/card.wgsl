// Zeichnet Körper, durchscheinende Körper und Linien der 3D-Ansicht. Rechnet wie der Weg ohne Grafikkarte.
// Alle Punkte kommen als Abstand zum Ziel der Kamera an. Tiefe: größer ist näher.

struct View {
    right: vec4f, // w: 2 / Breite des Ausschnitts
    up: vec4f,    // w: 2 / Höhe des Ausschnitts
    back: vec4f,  // w: Abstand der Kamera
    light: vec4f, // w: 1 mit Perspektive
    half: vec4f,  // w: halbe Tiefe der Szene ohne Perspektive
    clip: vec4f,  // Schnittebene: Richtung und Höhe
    cap: vec4f,   // w: 1 mit Schnitt
    size: vec4f,  // Bildgröße, Anteil der nahen Grenze, Tiefe von zwei Bildpunkten
    lines: vec4f, // Bezugspunkt der Linien, w: 1 mit Zebrastreifen
}
@group(0) @binding(0) var<uniform> v: View;
@group(1) @binding(0) var<storage, read> colors: array<u32>;

fn place(p: vec3f) -> vec4f {
    let q = vec3f(dot(p, v.right.xyz) * v.right.w, dot(p, v.up.xyz) * v.up.w, dot(p, v.back.xyz));
    if v.light.w > 0.5 {
        return vec4f(q.xy, v.size.z, (v.back.w - q.z) / v.back.w);
    }
    return vec4f(q.xy, 0.5 + q.z / (2.0 * v.half.w), 1.0);
}

struct Solid {
    @builtin(position) @invariant pos: vec4f,
    @location(0) at: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) @interpolate(flat) face: u32,
    @location(4) @interpolate(flat) tri: u32,
    @location(5) own: vec3f, // Lage im Körper, bezogen auf seine Mitte
    @location(6) @interpolate(flat) tex: u32,
    @location(7) @interpolate(flat) gloss: f32,
    @location(8) @interpolate(flat) open: f32, // offene Fläche mit zwei Seiten
    @location(9) @interpolate(flat) finish: vec2f, // Metall, Durchsicht
}
@vertex
fn solid(@builtin(vertex_index) i: u32, @location(0) p: vec3f, @location(1) n: vec4f, @location(2) face: u32, @location(3) off: vec4f, @location(4) color: vec4f, @location(5) info: vec4u, @location(6) finish: vec4f) -> Solid {
    var o: Solid;
    o.at = p + off.xyz;
    o.pos = place(o.at);
    o.normal = n.xyz;
    o.color = color.rgb;
    // Nummer 0 heißt: ohne eigene Farbe.
    o.face = select(0u, face + 1u, info.y > 0u);
    o.tri = select(0u, info.y + info.x + i / 3u + 1u, info.z > 0u);
    o.own = p;
    o.tex = info.w;
    o.gloss = color.a;
    o.open = off.w;
    o.finish = finish.xy;
    return o;
}
fn part(i: u32) -> f32 {
    return bitcast<f32>(colors[i]);
}
/// Weicher Farbwert aus einer Stufe der Textur, die sich an den Rändern wiederholt.
fn texel(at: u32, w: u32, h: u32, uv: vec2f) -> vec3f {
    let p = vec2f(fract(uv.x), 1.0 - fract(uv.y)) * vec2f(f32(w), f32(h)) - 0.5;
    let f = floor(p);
    let k = p - f;
    let a = vec2u((vec2i(f) + vec2i(i32(w), i32(h))) % vec2i(i32(w), i32(h)));
    let b = (a + 1u) % vec2u(w, h);
    let c = unpack4x8unorm(colors[at + a.y * w + a.x]).rgb;
    let d = unpack4x8unorm(colors[at + a.y * w + b.x]).rgb;
    let e = unpack4x8unorm(colors[at + b.y * w + a.x]).rgb;
    let g = unpack4x8unorm(colors[at + b.y * w + b.x]).rgb;
    return mix(mix(c, d, k.x), mix(e, g, k.x), k.y);
}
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
/// Textur von drei Seiten. Kopf: Breite, Höhe, Stufen, Kachelgröße, Drehung in Spalten, Mitte.
fn skin(t: u32, own: vec3f, n: vec3f, step: f32) -> vec3f {
    var w = colors[t];
    var h = colors[t + 1u];
    let turn = mat3x3f(part(t + 4u), part(t + 5u), part(t + 6u), part(t + 7u), part(t + 8u), part(t + 9u), part(t + 10u), part(t + 11u), part(t + 12u));
    let q = (turn * own + vec3f(part(t + 13u), part(t + 14u), part(t + 15u))) / part(t + 3u);
    if w == 0u {
        let m = normalize(turn * n);
        let base = unpack4x8unorm(colors[t + 2u]).rgb;
        if h > 3u {
            return traced(q, m, h % 4u, h / 4u, base, step / part(t + 3u));
        }
        return timber(q, m, h, base, step / part(t + 3u));
    }
    let level = min(u32(max(log2(step / part(t + 3u) * f32(w)), 0.0)), colors[t + 2u] - 1u);
    var at = t + 16u;
    for (var i = 0u; i < level; i++) {
        at += w * h;
        w = max(w / 2u, 1u);
        h = max(h / 2u, 1u);
    }
    let g = pow(abs(turn * n), vec3f(6.0));
    let k = g / max(g.x + g.y + g.z, 1e-12);
    return texel(at, w, h, q.yz) * k.x + texel(at, w, h, q.xz) * k.y + texel(at, w, h, q.xy) * k.z;
}
/// Helligkeit eines gedachten Raums, der sich in glatten Flächen spiegelt: Himmel, heller Horizont und zwei schmale
/// Lampen, die mit der Kamera wandern.
fn room(r: vec3f, gloss: f32) -> f32 {
    let rough = 1.0 - clamp(gloss, 0.0, 1.0);
    let w = 0.15 + 0.85 * rough;
    let x = dot(r, v.right.xyz);
    let s = 0.13 + 0.55 * rough;
    let lamps = 0.62 * (1.0 - smoothstep(0.05, s + 0.08, abs(x + 0.62))) + 0.4 * (1.0 - smoothstep(0.05, s + 0.08, abs(x - 0.8)));
    return 0.34 + 0.42 * smoothstep(-w, w, r.z) + 0.14 * (1.0 - smoothstep(0.0, 0.3 + rough, abs(r.z - 0.1))) + min(0.21 / s, 1.0) * lamps;
}
/// Beleuchteter Punkt mit vormultiplizierter Deckkraft. `far`: Innenseite eines durchsichtigen Körpers.
fn shade(i: Solid, front: bool, far: bool) -> vec4f {
    var c = i.color;
    let n = normalize(i.normal) * select(1.0, -1.0, far || !front && i.open > 0.5);
    let step = length(max(abs(dpdx(i.own)), abs(dpdy(i.own))));
    if i.tex > 0u {
        c = skin(i.tex - 1u, i.own, n, step);
    }
    if i.tri > 0u {
        let p = unpack4x8unorm(colors[i.tri - 1u]);
        if p.a > 0.0 {
            c = p.rgb;
        }
    }
    if i.face > 0u {
        let p = unpack4x8unorm(colors[i.face - 1u]);
        c = mix(c, p.rgb, p.a);
    }
    if v.lines.w > 0.5 {
        let r = 2.0 * dot(n, v.back.xyz) * n - v.back.xyz;
        c = vec3f(clamp(sin(asin(clamp(r.z + 0.25 * r.x, -1.0, 1.0)) * 14.0) * 6.0 + 0.5, 0.0, 1.0) * 0.92 + 0.04);
    }
    let key = max(dot(n, v.light.xyz), 0.0);
    let cos = max(dot(n, v.back.xyz), 0.0);
    let k = 0.26 + 0.14 * (0.5 + 0.5 * n.z) + 0.16 * cos + 0.52 * key;
    if v.lines.w > 0.5 {
        return vec4f(c * k, 1.0);
    }
    let shine = pow(max(dot(n, v.half.xyz), 0.0), 4.0 + 250.0 * i.gloss * i.gloss) * 0.38 * i.gloss;
    let edge = pow(max(1.0 - cos, 0.0), 5.0);
    let look = select(-v.back.xyz, normalize(i.at - v.back.xyz * v.back.w), v.light.w > 0.5);
    let env = room(look - 2.0 * dot(n, look) * n, i.gloss);
    let g = i.gloss * i.gloss;
    let mirror = env * (0.15 + 0.55 * edge) * g;
    let a = select(1.0, 1.0 - i.finish.y * (1.0 - 0.35 * edge * g), i.finish.y > 0.0);
    if i.finish.x > 0.5 {
        let f = c + (1.0 - c) * edge * 0.7;
        let m = a * select(1.0, 0.35, far);
        let s = select(1.0, 0.3, far) * select(1.0, 0.25 + 0.75 * m, i.finish.y > 0.0);
        return vec4f(c * k * 0.3 * m + f * (env * 0.95 + shine * 1.4) * s, m);
    }
    if far {
        return vec4f(c * k * a * 0.35 + (shine + mirror) * 0.3, a * 0.35);
    }
    return vec4f(c * k * a + shine + mirror, a);
}
@fragment
fn whole(i: Solid, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return shade(i, front, false);
}
@fragment
fn inside(i: Solid) -> @location(0) vec4f {
    return shade(i, false, true);
}
struct Cut {
    @location(0) color: vec4f,
    @builtin(sample_mask) mask: u32,
}
@fragment
fn cut(i: Solid, @builtin(front_facing) front: bool) -> Cut {
    var o: Cut;
    o.color = shade(i, front, false);
    // Jede der vier Abtaststellen für sich, damit die Schnittkante glatt bleibt.
    let h = dot(i.at, v.clip.xyz) - v.clip.w - 1e-5;
    let g = vec2f(dpdx(h), dpdy(h));
    let s = h + vec4f(dot(g, vec2f(-0.125, -0.375)), dot(g, vec2f(0.375, -0.125)), dot(g, vec2f(-0.375, 0.125)), dot(g, vec2f(0.125, 0.375)));
    let m = select(vec4u(0u), vec4u(1u, 2u, 4u, 8u), s <= vec4f(0.0));
    o.mask = m.x | m.y | m.z | m.w;
    if !front && i.open < 0.5 {
        // Innenseiten hinter der Schnittebene erscheinen als Schnittfläche mit Schraffur.
        let line = (u32(i.pos.x) + u32(i.pos.y)) % 9u == 0u;
        o.color = vec4f(v.cap.rgb * select(1.0, 0.72, line), 1.0);
    }
    return o;
}
@fragment
fn ghost(i: Solid) -> @location(0) vec4f {
    let a = 0.13 + 0.16 * (1.0 - abs(dot(normalize(i.normal), v.back.xyz)));
    return vec4f(i.color * a, a);
}

struct Line {
    @builtin(position) pos: vec4f,
    @location(0) @interpolate(flat) color: vec4f,
    @location(1) @interpolate(flat) ends: vec4f,
    @location(2) @interpolate(flat) half: f32,
}
@vertex
fn line(@builtin(vertex_index) i: u32, @location(0) p: vec3f, @location(1) q: vec3f, @location(2) color: vec4f, @location(3) width: f32) -> Line {
    var o: Line;
    // Negative Breite: auch durch Körper hindurch sichtbar.
    let over = width < 0.0;
    o.half = abs(width) * 0.5;
    o.color = color;
    o.pos = vec4f(2.0, 2.0, 2.0, 1.0);
    var a = p + v.lines.xyz;
    var b = q + v.lines.xyz;
    for (var k = 0; k < 2; k++) {
        var s = vec2f(1.0);
        if k == 0 && v.light.w > 0.5 {
            s = v.back.w * 0.998 - vec2f(dot(a, v.back.xyz), dot(b, v.back.xyz));
        }
        if k == 1 && v.cap.w > 0.5 && !over {
            s = v.clip.w + 1e-4 - vec2f(dot(a, v.clip.xyz), dot(b, v.clip.xyz));
        }
        if s.x < 0.0 && s.y < 0.0 {
            return o;
        }
        let m = mix(a, b, s.x / (s.x - s.y));
        if s.x < 0.0 {
            a = m;
        } else if s.y < 0.0 {
            b = m;
        }
    }
    let ca = place(a);
    let cb = place(b);
    let flip = vec2f(0.5, -0.5);
    let pa = (ca.xy / ca.w * flip + 0.5) * v.size.xy;
    let pb = (cb.xy / cb.w * flip + 0.5) * v.size.xy;
    o.ends = vec4f(pa, pb);
    let far = length(pb - pa);
    let d = select(vec2f(1.0, 0.0), (pb - pa) / max(far, 1e-6), far > 1e-4);
    let r = o.half + 1.0;
    let end = i == 1u || i == 2u || i == 4u;
    let side = select(-r, r, i == 2u || i == 4u || i == 5u);
    let at = select(pa - d * r, pb + d * r, end) + vec2f(-d.y, d.x) * side;
    let c = select(ca, cb, end);
    var z = c.z / c.w;
    if v.light.w > 0.5 {
        z += v.size.w / (c.w * c.w);
    } else {
        z += v.size.w;
    }
    o.pos = vec4f((at / v.size.xy - 0.5) / flip, select(min(z, 1.0), 1.0, over), 1.0);
    return o;
}
@fragment
fn stroke(i: Line) -> @location(0) vec4f {
    let d = i.ends.zw - i.ends.xy;
    let t = clamp(dot(i.pos.xy - i.ends.xy, d) / max(dot(d, d), 1e-9), 0.0, 1.0);
    let a = min(clamp(i.half + 0.5 - distance(i.ends.xy + d * t, i.pos.xy), 0.0, 1.0), i.half * 2.0) * i.color.a;
    return vec4f(i.color.rgb * a, a);
}
