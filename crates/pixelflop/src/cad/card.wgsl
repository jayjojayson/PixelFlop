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
    lines: vec4f, // Bezugspunkt der Linien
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
    @builtin(position) pos: vec4f,
    @location(0) at: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) @interpolate(flat) face: u32,
    @location(4) @interpolate(flat) tri: u32,
}
@vertex
fn solid(@builtin(vertex_index) i: u32, @location(0) p: vec3f, @location(1) n: vec4f, @location(2) face: u32, @location(3) off: vec4f, @location(4) color: vec4f, @location(5) info: vec4u) -> Solid {
    var o: Solid;
    o.at = p + off.xyz;
    o.pos = place(o.at);
    o.normal = n.xyz;
    o.color = color.rgb;
    // Nummer 0 heißt: ohne eigene Farbe.
    o.face = select(0u, face + 1u, info.y > 0u);
    o.tri = select(0u, info.y + info.x + i / 3u + 1u, info.z > 0u);
    return o;
}
fn shade(i: Solid) -> vec4f {
    var c = i.color;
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
    let n = normalize(i.normal);
    let key = max(dot(n, v.light.xyz), 0.0);
    let k = 0.26 + 0.14 * (0.5 + 0.5 * n.z) + 0.16 * max(dot(n, v.back.xyz), 0.0) + 0.52 * key;
    return vec4f(c * k + pow(max(dot(n, v.half.xyz), 0.0), 48.0) * 0.16, 1.0);
}
@fragment
fn whole(i: Solid) -> @location(0) vec4f {
    return shade(i);
}
struct Cut {
    @location(0) color: vec4f,
    @builtin(sample_mask) mask: u32,
}
@fragment
fn cut(i: Solid, @builtin(front_facing) front: bool) -> Cut {
    var o: Cut;
    o.color = shade(i);
    // Jede der vier Abtaststellen für sich, damit die Schnittkante glatt bleibt.
    let h = dot(i.at, v.clip.xyz) - v.clip.w - 1e-5;
    let g = vec2f(dpdx(h), dpdy(h));
    let s = h + vec4f(dot(g, vec2f(-0.125, -0.375)), dot(g, vec2f(0.375, -0.125)), dot(g, vec2f(-0.375, 0.125)), dot(g, vec2f(0.125, 0.375)));
    let m = select(vec4u(0u), vec4u(1u, 2u, 4u, 8u), s <= vec4f(0.0));
    o.mask = m.x | m.y | m.z | m.w;
    if !front {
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
