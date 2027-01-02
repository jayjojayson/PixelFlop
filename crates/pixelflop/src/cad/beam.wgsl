// Verfolgt Licht wie `trace.rs`, nur auf der Grafikkarte. Die Funktionen heißen gleich und rechnen dasselbe.
// Holz und Schliffe auf Metall kommen aus `grain.wgsl`.

struct Look {
    right: vec4f,  // ein Bildpunkt nach rechts, w: Breite
    up: vec4f,     // ein Bildpunkt nach oben, w: Höhe
    toward: vec4f, // zum Betrachter, w: Abstand
    at: vec4f,     // Ziel der Kamera, w: Halbmesser der Linse
    sharp: vec4f,  // Schärfepunkt, w: kleinster Abstand dazu
    sun: vec4f,    // w: Streuung
    light: vec4f,  // Licht der Sonne, w: 1 wenn sie scheint
    env: vec4f,    // Drehung, Helligkeit der Umgebung, des Bildes
    back: vec4f,   // Farbe dahinter, w: Licht am freien Boden
    floor: vec4f,  // Höhe, Spiegelung, Auslauf, w: Abstand von Flächen
    what: vec4u,   // Schalter, Umgebung, Zahl und Platz der Leuchten
    sky: vec4u,    // Größe des Rundumbilds und seines Felds
    more: vec4u,   // Platz des Fotos, Zahl der Knoten
}
struct Turn {
    first: u32,  // erste Zeile dieses Durchgangs
    rows: u32,
    rays: u32,
    past: u32,   // Strahlen, die schon belichtet sind
    top: u32,    // erste Zeile im Puffer
    layers: u32,
    clear: u32,
    pad: u32,
}
struct Node {
    lo: vec3f,
    at: u32,
    hi: vec3f,
    n: u32,
}
struct Tri {
    a: vec3f,
    item: u32,
    e: vec3f,
    n0: u32,
    f: vec3f,
    n1: u32,
    n2: u32,
    flat_: u32,
    color: u32,
    own: u32,
}
@group(0) @binding(0) var<uniform> l: Look;
@group(0) @binding(1) var<uniform> turn: Turn;
@group(0) @binding(2) var<storage, read> nodes: array<Node>;
@group(0) @binding(3) var<storage, read> tris: array<Tri>;
@group(0) @binding(4) var<storage, read> data: array<u32>;
@group(0) @binding(5) var<storage, read> image: array<u32>;
@group(0) @binding(6) var<storage, read_write> out: array<vec4f>;

const PI: f32 = 3.14159265;
const TAU: f32 = 6.28318531;
const FAR: f32 = 1e30;
const PERSP = 1u;
const FLOOR = 2u;
const CLEAR = 4u;
const BACK = 8u;
const PHOTO = 16u;
const SKY = 32u;
const CATCH = 64u;

fn on(f: u32) -> bool {
    return (l.what.x & f) != 0u;
}

// ---- Zufall ----

var<private> seed: u32;
fn dice(a: u32, b: u32) {
    var h = (a * 1973u + b * 9277477u) ^ 0x9e3779b9u;
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    h = (h ^ (h >> 15u)) * 0x846ca68bu;
    seed = (h ^ (h >> 16u)) | 1u;
}
fn roll() -> f32 {
    seed ^= seed << 13u;
    seed ^= seed >> 17u;
    seed ^= seed << 5u;
    return f32(seed >> 8u) / 16777216.0;
}

// ---- Auspacken ----

fn shared_(v: u32) -> vec3f {
    let e = f32(v >> 27u) - 15.0 - 9.0;
    return vec3f(f32(v & 511u), f32((v >> 9u) & 511u), f32((v >> 18u) & 511u)) * exp2(e);
}
fn normal(v: u32) -> vec3f {
    let p = unpack2x16snorm(v);
    let z = 1.0 - abs(p.x) - abs(p.y);
    let s = select(vec2f(-1.0), vec2f(1.0), p >= vec2f(0.0));
    let q = select((1.0 - abs(p.yx)) * s, p, z >= 0.0);
    return normalize(vec3f(q, z));
}
fn num(i: u32) -> f32 {
    return bitcast<f32>(data[i]);
}
fn vec(i: u32) -> vec3f {
    return vec3f(num(i), num(i + 1u), num(i + 2u));
}
fn linear(c: vec3f) -> vec3f {
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}

// ---- Treffer ----

struct Hit {
    t: f32,
    tri: u32,
    u: f32,
    v: f32,
}
const NONE = 0xffffffffu;
fn slab(i: u32, o: vec3f, inv: vec3f, far: f32) -> f32 {
    let a = (nodes[i].lo - o) * inv;
    let b = (nodes[i].hi - o) * inv;
    let p = min(a, b);
    let q = max(a, b);
    let lo = max(max(p.x, p.y), max(p.z, 0.0));
    let hi = min(min(q.x, q.y), min(q.z, far));
    return select(FAR * 2.0, lo, lo <= hi);
}
var<private> stack: array<u32, 64>;
fn strike(o: vec3f, d: vec3f, most: f32) -> Hit {
    var best = Hit(most, NONE, 0.0, 0.0);
    if l.more.y == 0u {
        return best;
    }
    let inv = 1.0 / select(d, vec3f(1e-12), abs(d) < vec3f(1e-12));
    var top = 1u;
    stack[0] = 0u;
    while top > 0u {
        top -= 1u;
        let i = stack[top];
        if slab(i, o, inv, best.t) > FAR {
            continue;
        }
        let n = nodes[i].n;
        let at = nodes[i].at;
        if n > 0u {
            for (var k = at; k < at + n; k++) {
                let e = tris[k].e;
                let f = tris[k].f;
                let h = cross(d, f);
                let det = dot(e, h);
                if abs(det) < 1e-12 {
                    continue;
                }
                let s = o - tris[k].a;
                let u = dot(s, h) / det;
                if u < 0.0 || u > 1.0 {
                    continue;
                }
                let q = cross(s, e);
                let v = dot(d, q) / det;
                let t = dot(f, q) / det;
                if v >= 0.0 && u + v <= 1.0 && t > 1e-6 && t < best.t {
                    best = Hit(t, k, u, v);
                }
            }
            continue;
        }
        let a = slab(i + 1u, o, inv, best.t);
        let b = slab(at, o, inv, best.t);
        // Das nähere Kind zuerst.
        let near = select(at, i + 1u, a < b);
        let other = select(i + 1u, at, a < b);
        if max(a, b) < FAR && top < 64u {
            stack[top] = other;
            top += 1u;
        }
        if min(a, b) < FAR && top < 64u {
            stack[top] = near;
            top += 1u;
        }
    }
    return best;
}
fn dark(from_: vec3f, d: vec3f, most: f32) -> bool {
    var o = from_;
    var far = most;
    for (var i = 0; i < 8; i++) {
        let h = strike(o, d, far);
        if h.tri == NONE {
            return false;
        }
        if num(tris[h.tri].item * 24u + 5u) <= 0.5 {
            return true;
        }
        o += d * (h.t + l.floor.w);
        far -= h.t + l.floor.w;
    }
    return true;
}
struct Meet {
    hit: bool,
    floor: bool,
    metal: bool,
    t: f32,
    p: vec3f,
    gloss: f32,
    n: vec3f,
    clear: f32,
    flat_: vec3f,
    color: vec3f,
}
fn texel(at: u32, w: u32, h: u32, uv: vec2f) -> vec3f {
    let p = vec2f(fract(uv.x), 1.0 - fract(uv.y)) * vec2f(f32(w), f32(h)) - 0.5;
    let f = floor(p);
    let k = p - f;
    let a = vec2u((vec2i(f) + vec2i(i32(w), i32(h))) % vec2i(i32(w), i32(h)));
    let b = (a + 1u) % vec2u(w, h);
    let c = unpack4x8unorm(data[at + a.y * w + a.x]).rgb;
    let d = unpack4x8unorm(data[at + a.y * w + b.x]).rgb;
    let e = unpack4x8unorm(data[at + b.y * w + a.x]).rgb;
    let g = unpack4x8unorm(data[at + b.y * w + b.x]).rgb;
    return mix(mix(c, d, k.x), mix(e, g, k.x), k.y);
}
fn skin(b: u32, p: vec3f, n: vec3f) -> vec3f {
    let m = mat3x3f(vec(b + 12u), vec(b + 15u), vec(b + 18u));
    let q = (m * p + vec(b + 21u)) / num(b + 8u);
    let s = m * n;
    let info = data[b + 7u];
    if data[b + 6u] == 1u {
        let base = unpack4x8unorm(data[b + 9u]).rgb;
        if info > 3u {
            return traced(q, s, info % 4u, info / 4u, base, 0.0);
        }
        return timber(q, s, info, base, 0.0);
    }
    let g = pow(abs(s), vec3f(6.0));
    let k = g / max(g.x + g.y + g.z, 1e-12);
    let at = data[b + 10u];
    let h = data[b + 9u];
    return texel(at, info, h, q.yz) * k.x + texel(at, info, h, q.xz) * k.y + texel(at, info, h, q.xy) * k.z;
}
fn meet(o: vec3f, d: vec3f) -> Meet {
    let h = strike(o, d, FAR);
    var m: Meet;
    if on(FLOOR) && d.z < -1e-6 {
        let t = (l.floor.x - o.z) / d.z;
        if t > 1e-4 && t < h.t {
            m.hit = true;
            m.floor = true;
            m.t = t;
            m.p = o + d * t;
            m.n = vec3f(0.0, 0.0, 1.0);
            m.flat_ = m.n;
            m.gloss = 0.9;
            m.color = clamp(l.back.rgb, vec3f(0.02), vec3f(0.92));
            return m;
        }
    }
    if h.tri == NONE {
        return m;
    }
    let b = tris[h.tri].item * 24u;
    m.hit = true;
    m.t = h.t;
    m.p = o + d * h.t;
    m.n = normalize(normal(tris[h.tri].n0) * (1.0 - h.u - h.v) + normal(tris[h.tri].n1) * h.u + normal(tris[h.tri].n2) * h.v);
    m.flat_ = normal(tris[h.tri].flat_);
    m.gloss = num(b + 3u);
    m.metal = data[b + 4u] > 0u;
    m.clear = num(b + 5u);
    if tris[h.tri].own > 0u {
        m.color = shared_(tris[h.tri].color);
    } else if data[b + 6u] > 0u {
        m.color = linear(skin(b, m.p, m.n));
    } else {
        m.color = vec(b);
    }
    return m;
}

// ---- Umgebung ----

fn spun(d: vec3f, back: f32) -> vec3f {
    let s = l.env.x * back;
    let c = l.env.y;
    return vec3f(d.x * c + d.y * s, d.y * c - d.x * s, d.z);
}
fn soft(x: f32, w: f32, e: f32) -> f32 {
    return clamp((w - abs(x)) / e, 0.0, 1.0);
}
fn side(a: f32, at: f32, up: f32) -> f32 {
    let w = (a - at + 9.424778) - floor((a - at + 9.424778) / TAU) * TAU - PI;
    return soft(w, 0.22, 0.05) * soft(up - 0.32, 0.38, 0.06);
}
fn around_(d: vec3f) -> vec3f {
    let up = d.z;
    switch l.what.y {
        case 0u: {
            let base = mix(vec3f(0.36, 0.37, 0.39), vec3f(0.82, 0.84, 0.88), clamp(up * 0.5 + 0.5, 0.0, 1.0));
            var top = 0.0;
            if up > 0.0 {
                top = soft(d.x / up, 0.75, 0.12) * soft(d.y / up, 0.45, 0.12) * 3.6;
            }
            let a = atan2(d.y, d.x);
            return base + vec3f(1.0, 0.99, 0.97) * (top + 2.4 * side(a, -2.5, up) + 1.7 * side(a, -0.35, up));
        }
        case 1u: {
            if up > 0.0 {
                return mix(vec3f(0.86, 0.92, 1.0), vec3f(0.24, 0.45, 0.86), sqrt(up));
            }
            return mix(vec3f(0.62, 0.62, 0.6), vec3f(0.4, 0.39, 0.37), min(-up * 3.0, 1.0));
        }
        case 2u: {
            if up > 0.0 {
                return mix(vec3f(1.25, 0.62, 0.32), vec3f(0.16, 0.2, 0.42), pow(up, 0.42));
            }
            return mix(vec3f(0.5, 0.32, 0.24), vec3f(0.16, 0.13, 0.14), min(-up * 3.0, 1.0));
        }
        default: {
            var top = 0.0;
            if up > 0.0 {
                top = soft(d.x / up + 0.4, 0.5, 0.1) * soft(d.y / up + 0.3, 0.5, 0.1) * 7.0;
            }
            return vec3f(0.035, 0.037, 0.045) + vec3f(1.0, 0.95, 0.88) * top;
        }
    }
}
fn spot(d: vec3f) -> vec2f {
    return vec2f(fract(0.5 - atan2(d.y, d.x) / TAU), acos(clamp(d.z, -1.0, 1.0)) / PI);
}
fn pixel(x: i32, y: i32) -> vec3f {
    let w = i32(l.sky.x);
    return shared_(image[u32(min(y, i32(l.sky.y) - 1) * w + ((x % w) + w) % w)]);
}
fn pano(d: vec3f) -> vec3f {
    let s = spot(d);
    let p = vec2f(s.x * f32(l.sky.x) - 0.5, clamp(s.y * f32(l.sky.y) - 0.5, 0.0, f32(l.sky.y) - 1.0));
    let f = floor(p);
    let k = p - f;
    let i = vec2i(f);
    return mix(mix(pixel(i.x, i.y), pixel(i.x + 1, i.y), k.x), mix(pixel(i.x, i.y + 1), pixel(i.x + 1, i.y + 1), k.x), k.y);
}
fn sky(d: vec3f) -> vec3f {
    let q = spun(d, 1.0);
    if on(SKY) {
        return pano(q) * l.env.z;
    }
    return around_(q) * l.env.z;
}
fn odds(d: vec3f) -> f32 {
    let s = spot(d);
    let g = vec2f(l.sky.zw);
    let c = min(vec2u(s * g), l.sky.zw - 1u);
    return bitcast<f32>(image[l.sky.x * l.sky.y + c.y * l.sky.z + c.x]) * g.x * g.y / (2.0 * PI * PI * max(sin(s.y * PI), 1e-4));
}
/// Zielt auf eine helle Stelle des Rundumbilds; w ist die Wahrscheinlichkeit, 0 ohne Treffer.
fn bright() -> vec4f {
    if !on(SKY) || l.env.z <= 0.0 {
        return vec4f(0.0);
    }
    let r = vec3f(roll(), roll(), roll());
    let n = l.sky.z * l.sky.w;
    let at = l.sky.x * l.sky.y + n;
    var lo = 0u;
    var hi = n;
    while lo < hi {
        let m = (lo + hi) / 2u;
        if bitcast<f32>(image[at + m]) < r.x {
            lo = m + 1u;
        } else {
            hi = m;
        }
    }
    let i = min(lo, n - 1u);
    let u = (f32(i % l.sky.z) + r.y) / f32(l.sky.z);
    let v = (f32(i / l.sky.z) + r.z) / f32(l.sky.w) * PI;
    let w = (0.5 - u) * TAU;
    let q = vec3f(sin(v) * cos(w), sin(v) * sin(w), cos(v));
    return vec4f(spun(q, -1.0), odds(q));
}
fn share(d: vec3f, pdf: f32) -> f32 {
    if on(SKY) && pdf < FAR {
        return pdf / max(pdf + odds(spun(d, 1.0)), 1e-9);
    }
    return 1.0;
}

// ---- Leuchten ----

struct Shine {
    d: vec3f,
    t: f32,
    c: vec3f,
}
fn turned(n: vec3f, v: vec3f) -> vec3f {
    let a = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(n.x) < 0.6);
    let u = normalize(cross(a, n));
    return u * v.x + cross(n, u) * v.y + n * v.z;
}
fn cone(b: u32, c: f32) -> f32 {
    let t = clamp((c - num(b + 15u)) / max(num(b + 11u) - num(b + 15u), 1e-6), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}
/// Licht einer Leuchte an einem Punkt; ohne Licht ist die Farbe schwarz.
fn shine(b: u32, p: vec3f) -> Shine {
    let r = vec2f(roll(), roll());
    let form = num(b + 19u);
    var q = vec2f(sqrt(r.x) * cos(r.y * TAU), sqrt(r.x) * sin(r.y * TAU));
    if form == 0.0 {
        q = 2.0 * r - 1.0;
    }
    let at = vec(b);
    var u = vec(b + 8u);
    var v = vec(b + 12u);
    if form == 1.0 {
        let w = normalize(at - p);
        u = normalize(cross(select(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, 1.0), abs(w.z) < 0.9), w));
        v = cross(w, u);
    }
    let half = num(b + 3u);
    let way = at + u * q.x * half + v * q.y * half - p;
    let d2 = dot(way, way);
    let t = max(sqrt(d2), 1e-9);
    let d = way / t;
    let c = -dot(d, vec(b + 4u));
    var k = 1.0;
    if form == 0.0 {
        k = max(c, 0.0);
    } else if form == 2.0 {
        k = cone(b, c);
    }
    return Shine(d, t, vec(b + 16u) * k / max(d2, num(b + 7u)));
}
/// Die Leuchten selbst, wie sie sich in glatten Flächen spiegeln.
fn seen(o: vec3f, d: vec3f, far: f32) -> vec3f {
    var sum = vec3f(0.0);
    for (var i = 0u; i < l.what.z; i++) {
        let b = l.what.w + i * 20u;
        let w = vec(b) - o;
        let n = vec(b + 4u);
        let form = num(b + 19u);
        let r = num(b + 3u);
        let c = -dot(d, n);
        var t = dot(w, d);
        var k = 0.0;
        if form == 1.0 {
            let q = w - d * t;
            if dot(q, q) < r * r {
                k = 1.0 / (PI * r * r);
            }
        } else if c >= 1e-4 {
            t = -dot(w, n) / c;
            let q = d * t - w;
            let x = dot(q, vec(b + 8u));
            let y = dot(q, vec(b + 12u));
            if form == 0.0 && abs(x) < r && abs(y) < r {
                k = 1.0 / (4.0 * r * r);
            } else if form == 2.0 && x * x + y * y < r * r {
                k = cone(b, c) / (PI * r * r);
            }
        }
        if t > 0.0 && t < far && k > 0.0 {
            let v = vec(b + 16u) * k;
            sum += v * min(12.0 / max(max(v.x, v.y), max(v.z, 1e-9)), 1.0);
        }
    }
    return sum;
}
fn aim() -> vec3f {
    let r = sqrt(roll()) * l.sun.w;
    let a = roll() * TAU;
    return normalize(turned(l.sun.xyz, vec3f(r * cos(a), r * sin(a), 1.0)));
}
/// Sonne und Leuchten der Reihe nach: 0 ist die Sonne. Weit hinten im Weg genügt eine Leuchte.
struct Each {
    from_: u32,
    to: u32,
    k: f32,
}
fn each(depth: u32) -> Each {
    let n = l.what.z;
    if depth == 0u || n < 2u {
        return Each(0u, n, 1.0);
    }
    let i = min(u32(roll() * f32(n)), n - 1u);
    return Each(i, i + 1u, f32(n));
}
fn sunny() -> Shine {
    if l.light.w > 0.5 {
        return Shine(aim(), FAR, l.light.rgb);
    }
    return Shine(vec3f(0.0, 0.0, 1.0), FAR, vec3f(0.0));
}
fn lamp(i: u32, p: vec3f, k: f32) -> Shine {
    var s = shine(l.what.w + i * 20u, p);
    s.t *= 0.9999;
    s.c *= k;
    return s;
}

// ---- Weg des Lichts ----

fn gleam(s: Shine, o: vec3f, n: vec3f, d: vec3f, rough: f32, c: f32) -> vec3f {
    if dot(n, s.d) <= 0.0 || max(s.c.x, max(s.c.y, s.c.z)) <= 0.0 {
        return vec3f(0.0);
    }
    let h = normalize(s.d - d);
    let nh = max(dot(n, h), 0.0);
    let a2 = rough * rough;
    let q = nh * nh * (a2 - 1.0) + 1.0;
    let g = a2 / (PI * q * q);
    if dark(o, s.d, s.t) {
        return vec3f(0.0);
    }
    return s.c * min(g / (4.0 * max(c, 0.15)), 4.0);
}
fn matt(s: Shine, o: vec3f, n: vec3f) -> vec3f {
    let nl = dot(n, s.d);
    if nl <= 0.0 || max(s.c.x, max(s.c.y, s.c.z)) <= 0.0 || dark(o, s.d, s.t) {
        return vec3f(0.0);
    }
    return s.c * nl / PI;
}
/// Licht aus einer Richtung; w ist 1, wenn es vom ersten Treffer als Glanz zurückkam.
fn trace(o_: vec3f, d_: vec3f, first: Meet) -> vec4f {
    var o = o_;
    var d = d_;
    var sum = vec3f(0.0);
    var left = vec3f(1.0);
    var m = first;
    var see = false;
    var pdf = FAR;
    var gloss = 0.0;
    for (var depth = 0u; depth < 8u; depth++) {
        if depth > 0u {
            m = meet(o, d);
        }
        if see {
            sum += left * seen(o, d, select(FAR, m.t, m.hit));
        }
        if !m.hit {
            var s = sky(d) * share(d, pdf);
            if depth > 0u {
                s = min(s, vec3f(6.0));
            }
            return vec4f(sum + left * s, gloss);
        }
        let enter = dot(d, m.flat_) < 0.0;
        let side = select(-1.0, 1.0, enter);
        var n = m.n * side;
        if dot(n, d) > -1e-3 {
            n = m.flat_ * side;
        }
        let off = m.flat_ * side * l.floor.w;
        let c = clamp(-dot(d, n), 0.0, 1.0);
        let r = clamp(1.0 - m.gloss, 0.0, 1.0);
        let rough = max(r * r, 0.002);
        let edge = pow(1.0 - c, 5.0);
        var mirror = (0.04 + 0.96 * edge) * (0.25 + 0.75 * m.gloss);
        if m.floor {
            mirror = l.floor.y * (0.25 + 0.75 * pow(1.0 - c, 3.0));
        } else if m.metal {
            mirror = 1.0;
        }
        let chance = select(mirror, 0.25, depth == 0u && !m.floor && mirror > 0.0 && mirror < 0.25);
        if roll() < chance {
            gloss = max(gloss, select(0.0, 1.0, depth == 0u && !m.metal));
            left *= mirror / chance;
            if m.metal && !m.floor {
                left *= m.color + (1.0 - m.color) * edge;
            }
            o = m.p + off;
            if rough > 0.05 {
                sum += left * gleam(sunny(), o, n, d, rough, c);
                let e = each(depth);
                for (var i = e.from_; i < e.to; i++) {
                    sum += left * gleam(lamp(i, o, e.k), o, n, d, rough, c);
                }
            }
            see = rough <= 0.05;
            pdf = FAR;
            let a = roll();
            let b = roll() * TAU;
            let z = sqrt(max((1.0 - a) / (1.0 + (rough * rough - 1.0) * a), 0.0));
            let q = sqrt(max(1.0 - z * z, 0.0));
            let w = turned(n, vec3f(q * cos(b), q * sin(b), z));
            var s = d - w * 2.0 * dot(d, w);
            if dot(s, n) <= 0.0 {
                s -= n * 2.0 * dot(s, n);
            }
            d = normalize(s);
        } else if m.clear > 0.0 && roll() < m.clear {
            left *= (1.0 - mirror) / (1.0 - chance);
            let eta = select(1.45, 1.0 / 1.45, enter);
            let k = 1.0 - eta * eta * (1.0 - c * c);
            if enter {
                left *= 0.35 + 0.65 * m.color;
            }
            if k < 0.0 {
                d = normalize(d + n * 2.0 * c);
                o = m.p + off;
            } else {
                d = normalize(d * eta + n * (eta * c - sqrt(k)));
                o = m.p - off;
            }
        } else {
            left *= m.color * (1.0 - mirror) / (1.0 - chance);
            o = m.p + off;
            sum += left * matt(sunny(), o, n);
            let e = each(depth);
            for (var i = e.from_; i < e.to; i++) {
                sum += left * matt(lamp(i, o, e.k), o, n);
            }
            let b = bright();
            if b.w > 0.0 {
                let q = dot(n, b.xyz) / PI;
                if q > 0.0 && !dark(o, b.xyz, FAR) {
                    sum += left * sky(b.xyz) * q / (b.w + q);
                }
            }
            let x = roll();
            let y = roll() * TAU;
            d = normalize(turned(n, vec3f(sqrt(x) * cos(y), sqrt(x) * sin(y), sqrt(1.0 - x))));
            see = false;
            pdf = max(dot(n, d) / PI, 1e-6);
        }
        if depth > 2u {
            let q = min(max(left.x, max(left.y, left.z)), 0.95);
            if roll() > q {
                break;
            }
            left /= q;
        }
    }
    return vec4f(sum, gloss);
}

// ---- Bildpunkte ----

fn lum(c: vec3f) -> f32 {
    return dot(c, vec3f(0.3, 0.5, 0.2));
}
fn behind(x: u32, y: u32, d: vec3f) -> vec3f {
    if on(BACK) {
        return l.back.rgb;
    }
    if on(PHOTO) {
        return shared_(image[l.more.x + y * u32(l.right.w) + x]);
    }
    return sky(d) * l.env.w;
}
/// Wie viel Licht dem Boden fehlt, und wie viel er bekäme.
fn ground(p: vec3f) -> vec2f {
    var loss = 0.0;
    var whole = l.back.w;
    let s = sunny();
    let v = lum(s.c) * max(s.d.z, 0.0) / PI;
    if v > 0.0 && dark(p, s.d, s.t) {
        loss += v;
    }
    for (var i = 0u; i < l.what.z; i++) {
        let s = lamp(i, p, 1.0);
        let v = lum(s.c) * max(s.d.z, 0.0) / PI;
        whole += v;
        if v > 0.0 && dark(p, s.d, s.t) {
            loss += v;
        }
    }
    let b = bright();
    if b.w > 0.0 {
        let v = max(b.z, 0.0) / PI;
        if v > 0.0 && dark(p, b.xyz, FAR) {
            loss += lum(sky(b.xyz)) * v / (b.w + v) * 0.8;
        }
    }
    let x = roll();
    let y = roll() * TAU;
    let q = vec3f(sqrt(x) * cos(y), sqrt(x) * sin(y), sqrt(1.0 - x));
    if dark(p, q, FAR) {
        loss += lum(sky(q)) * share(q, max(q.z, 1e-6) / PI) * 0.8;
    }
    return vec2f(loss, whole);
}
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let w = u32(l.right.w);
    let x = id.x;
    let y = turn.first + id.y;
    if x >= w || id.y >= turn.rows {
        return;
    }
    dice(x + 1u + turn.past * 7919u, y + 1u + turn.past * 104729u);
    var at = vec4f(roll(), roll(), roll(), roll());
    var c = vec4f(0.0);
    var nz = vec4f(0.0);
    var kv = vec4f(0.0);
    var glow = vec4f(0.0);
    var gleam_ = vec4f(0.0);
    var body = vec4f(0.0);
    for (var i = 0u; i < turn.rays; i++) {
        at = fract(at + vec4f(0.8566748838545029, 0.733891856627126, 0.6287067210379112, 0.5385972546907032));
        let px = vec2f(f32(x), f32(y)) + at.xy;
        let p = l.at.xyz + l.right.xyz * (px.x - l.right.w * 0.5) + l.up.xyz * (l.up.w * 0.5 - px.y);
        var o = p + l.toward.xyz * l.toward.w;
        var d = -l.toward.xyz;
        if on(PERSP) {
            o = l.at.xyz + l.toward.xyz * l.toward.w;
            d = normalize(p - o);
        }
        if l.at.w > 0.0 {
            let z = max(dot(o - l.sharp.xyz, l.toward.xyz), l.sharp.w);
            let q = o + d * (z / -min(dot(d, l.toward.xyz), -1e-6));
            let r = sqrt(at.z) * l.at.w;
            let a = at.w * TAU;
            o += normalize(l.right.xyz) * r * cos(a) + normalize(l.up.xyz) * r * sin(a);
            d = normalize(q - o);
        }
        let m = meet(o, d);
        var add = vec3f(0.0);
        if m.hit && m.floor && on(CATCH) {
            let up = vec3f(0.0, 0.0, 1.0);
            let p = m.p + up * l.floor.w;
            let g = ground(p);
            let far = m.t / l.floor.z;
            let shade = max(1.0 - g.x / max(g.y, 1e-4) * clamp(1.0 - far * far, 0.0, 1.0), 0.0);
            var s = l.floor.y * (0.25 + 0.75 * pow(1.0 - clamp(-d.z, 0.0, 1.0), 3.0));
            var light = vec3f(0.0);
            if s > 0.0 {
                let see = vec3f(d.xy, -d.z);
                let m = meet(p, see);
                if m.hit {
                    light = min(trace(p, see, m).rgb, vec3f(4.0)) * l.env.w;
                } else {
                    s = 0.0;
                }
            }
            glow += vec4f(light * s, s);
            body.w += 1.0 - shade;
            add = light * s;
            if on(CLEAR) {
                c.w += 1.0 - shade * (1.0 - s);
            } else {
                add += behind(x, y, d) * shade * (1.0 - s);
                c.w += 1.0;
            }
            nz += vec4f(up, 0.0);
            kv += vec4f(1.0, 1.0, 1.0, 0.0);
        } else if m.hit {
            nz += vec4f(m.n, m.t);
            kv += vec4f(m.color, 0.0);
            c.w += 1.0;
            let s = trace(o, d, m);
            add = min(s.rgb, vec3f(12.0)) * l.env.w;
            if !m.floor {
                gleam_ += vec4f(add * s.w, 1.0);
                body += vec4f(add, 0.0);
            }
        } else if !on(CLEAR) {
            add = behind(x, y, d);
            kv += vec4f(1.0, 1.0, 1.0, 0.0);
            c.w += 1.0;
        }
        // Ein einzelner unbrauchbarer Strahl darf den Bildpunkt nicht verderben.
        if !(dot(add, vec3f(1.0)) < FAR) {
            add = vec3f(0.0);
        }
        c += vec4f(add, 0.0);
        let v = lum(add);
        kv.w += v * v;
    }
    let size = select(3u, 6u, turn.layers > 0u);
    let to = ((y - turn.top) * w + x) * size;
    let keep = select(1.0, 0.0, turn.clear > 0u);
    out[to] = out[to] * keep + c;
    out[to + 1u] = out[to + 1u] * keep + nz;
    out[to + 2u] = out[to + 2u] * keep + kv;
    if turn.layers > 0u {
        out[to + 3u] = out[to + 3u] * keep + glow;
        out[to + 4u] = out[to + 4u] * keep + gleam_;
        out[to + 5u] = out[to + 5u] * keep + body;
    }
}
