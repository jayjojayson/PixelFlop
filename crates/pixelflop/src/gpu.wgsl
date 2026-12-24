// Rechnet Ebenen zusammen. Jede Formel entspricht Zeile für Zeile der Fassung für den Prozessor
// in pixelflop-core (compose.rs, blend.rs, adjust.rs, color.rs).

struct P {
    // Ausschnitt im Dokument: x, y, Breite, Höhe
    block: vec4i,
    // Lage der Quelle und der Maske, ebenso
    src: vec4i,
    veil: vec4i,
    // Links, oben, rechts, unten
    rect: vec4i,
    color: vec4f,
    black: f32,
    k: f32,
    kind: u32,
    mode: u32,
    // 1 Lab, 2 CMYK, 4 mit Maske
    flags: u32,
    // 0 Zwischenbild, 1 feste Farbe, 2 8 Bit, 3 16 Bit, 4 Gleitkomma, 5 Füllung
    fmt: u32,
    // Beginn des Schwarzkanals in der Quelle, 0 ohne
    koff: u32,
    adj: u32,
    // 1 Umweg über Lab, 2 Ergebnis grau
    wrap: u32,
    // 0 8 Bit, 1 Gleitkomma
    out: u32,
    pad0: u32,
    pad1: u32,
}

@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read_write> dst: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> dst_k: array<f32>;
@group(0) @binding(3) var<storage, read> src: array<vec4f>;
@group(0) @binding(4) var<storage, read> src_k: array<f32>;
@group(0) @binding(5) var<storage, read> raw: array<u32>;
@group(0) @binding(6) var<storage, read> veil: array<u32>;
@group(0) @binding(7) var<storage, read> tab: array<f32>;

const NORMAL = 0u;
const DISSOLVE = 1u;

fn lum(c: vec3f) -> f32 {
    return 0.3 * c.x + 0.59 * c.y + 0.11 * c.z;
}
fn hi3(c: vec3f) -> f32 {
    return max(max(c.x, c.y), c.z);
}
fn lo3(c: vec3f) -> f32 {
    return min(min(c.x, c.y), c.z);
}
fn clip_color(c: vec3f) -> vec3f {
    let l = lum(c);
    let n = lo3(c);
    let x = hi3(c);
    var o = c;
    if n < 0.0 {
        o = l + (o - l) * l / (l - n);
    }
    if x > 1.0 {
        o = l + (o - l) * (1.0 - l) / (x - l);
    }
    return o;
}
fn set_lum(c: vec3f, l: f32) -> vec3f {
    return clip_color(c + (l - lum(c)));
}
fn sat(c: vec3f) -> f32 {
    return hi3(c) - lo3(c);
}
fn set_sat(c: vec3f, s: f32) -> vec3f {
    let n = lo3(c);
    let x = hi3(c);
    if x > n {
        return (c - n) * s / (x - n);
    }
    return vec3f(0.0);
}
fn burn(b: f32, s: f32) -> f32 {
    if b >= 1.0 { return 1.0; }
    if s <= 0.0 { return 0.0; }
    return 1.0 - min((1.0 - b) / s, 1.0);
}
fn dodge(b: f32, s: f32) -> f32 {
    if b <= 0.0 { return 0.0; }
    if s >= 1.0 { return 1.0; }
    return min(b / (1.0 - s), 1.0);
}
fn hard(b: f32, s: f32) -> f32 {
    if s <= 0.5 { return 2.0 * b * s; }
    return 1.0 - 2.0 * (1.0 - b) * (1.0 - s);
}
fn one(mode: u32, b: f32, s: f32) -> f32 {
    switch mode {
        case 2u: { return min(b, s); }
        case 3u: { return b * s; }
        case 4u: { return burn(b, s); }
        case 5u: { return max(b + s - 1.0, 0.0); }
        case 7u: { return max(b, s); }
        case 8u: { return b + s - b * s; }
        case 9u: { return dodge(b, s); }
        case 10u: { return min(b + s, 1.0); }
        case 12u: { return hard(s, b); }
        case 13u: {
            if s <= 0.5 { return b - (1.0 - 2.0 * s) * b * (1.0 - b); }
            var d = sqrt(max(b, 0.0));
            if b <= 0.25 { d = ((16.0 * b - 12.0) * b + 4.0) * b; }
            return b + (2.0 * s - 1.0) * (d - b);
        }
        case 14u: { return hard(b, s); }
        case 15u: {
            if s <= 0.5 { return burn(b, 2.0 * s); }
            return dodge(b, 2.0 * s - 1.0);
        }
        case 16u: { return clamp(b + 2.0 * s - 1.0, 0.0, 1.0); }
        case 17u: {
            if s <= 0.5 { return min(b, 2.0 * s); }
            return max(b, 2.0 * s - 1.0);
        }
        case 18u: { return select(0.0, 1.0, b + s >= 1.0); }
        case 19u: { return abs(b - s); }
        case 20u: { return b + s - 2.0 * b * s; }
        case 21u: { return max(b - s, 0.0); }
        case 22u: {
            if s <= 0.0 { return 1.0; }
            return min(b / s, 1.0);
        }
        default: { return s; }
    }
}
fn blend(mode: u32, b: vec3f, s: vec3f) -> vec3f {
    switch mode {
        case 6u: { return select(b, s, lum(s) < lum(b)); }
        case 11u: { return select(b, s, lum(s) > lum(b)); }
        case 23u: { return set_lum(set_sat(s, sat(b)), lum(b)); }
        case 24u: { return set_lum(set_sat(b, sat(s)), lum(b)); }
        case 25u: { return set_lum(s, lum(b)); }
        case 26u: { return set_lum(b, lum(s)); }
        default: { return vec3f(one(mode, b.x, s.x), one(mode, b.y, s.y), one(mode, b.z, s.z)); }
    }
}
fn blend_black(mode: u32, b: f32, s: f32) -> f32 {
    if mode >= 23u && mode <= 25u { return b; }
    if mode == 26u { return s; }
    return blend(mode, vec3f(b), vec3f(s)).x;
}

// Die letzten achtzehn Werte der Tabelle: Matrizen des Arbeitsraums hinter Lab nach XYZ und zurück.
const D50 = vec3f(0.9642, 1.0, 0.8249);
const WIDE_GAMMA = 1.80078125;
fn wide(back: u32, v: vec3f) -> vec3f {
    let o = arrayLength(&tab) - 18u + back * 9u;
    return vec3f(
        tab[o] * v.x + tab[o + 1u] * v.y + tab[o + 2u] * v.z,
        tab[o + 3u] * v.x + tab[o + 4u] * v.y + tab[o + 5u] * v.z,
        tab[o + 6u] * v.x + tab[o + 7u] * v.y + tab[o + 8u] * v.z,
    );
}
fn lab_to_wide(c: vec3f) -> vec3f {
    let y = (c.x * 100.0 + 16.0) / 116.0;
    let f = vec3f(y + (c.y * 255.0 - 128.0) / 500.0, y, y - (c.z * 255.0 - 128.0) / 200.0);
    let x = D50 * select((f - 4.0 / 29.0) * 0.12841855, f * f * f, f > vec3f(6.0 / 29.0));
    return pow(clamp(wide(1u, x), vec3f(0.0), vec3f(1.0)), vec3f(1.0 / WIDE_GAMMA));
}
fn wide_to_lab(c: vec3f) -> vec3f {
    let t = wide(0u, pow(max(c, vec3f(0.0)), vec3f(WIDE_GAMMA))) / D50;
    let f = select(t * 7.787037 + 4.0 / 29.0, pow(max(t, vec3f(1e-9)), vec3f(1.0 / 3.0)), t > vec3f(0.008856452));
    return clamp(vec3f((116.0 * f.y - 16.0) / 100.0, (500.0 * (f.x - f.y) + 128.0) / 255.0, (200.0 * (f.y - f.z) + 128.0) / 255.0), vec3f(0.0), vec3f(1.0));
}
fn mix_mode(mode: u32, b: vec3f, s: vec3f) -> vec3f {
    if (p.flags & 1u) != 0u {
        return wide_to_lab(blend(mode, lab_to_wide(b), lab_to_wide(s)));
    }
    return blend(mode, b, s);
}

fn noise(x: i32, y: i32) -> f32 {
    var h = (bitcast<u32>(x) * 0x9E3779B1u) ^ (bitcast<u32>(y) * 0x85EBCA77u);
    h ^= h >> 15u;
    h *= 0xC2B2AE3Du;
    h ^= h >> 13u;
    return f32(h & 0xffffu) / 65536.0;
}

struct Px {
    c: vec4f,
    k: f32,
}
// Mischt eine vormultiplizierte Quelle auf den Hintergrund.
fn over(b: Px, s: Px, amount: f32, mode: u32, x: i32, y: i32) -> Px {
    var sa = s.c.w * amount;
    var k = amount;
    if sa <= 0.0 { return b; }
    if mode == DISSOLVE {
        if noise(x, y) >= sa { return b; }
        k = 1.0 / s.c.w;
        sa = 1.0;
    }
    var o: Px;
    let ba = b.c.w;
    if mode <= 1u || ba <= 0.0 {
        o.c = s.c * k + b.c * (1.0 - sa);
        o.k = s.k * k + b.k * (1.0 - sa);
    } else {
        let cs = s.c.xyz / s.c.w;
        let m = mix_mode(mode, b.c.xyz / ba, cs);
        o.c = vec4f(cs * sa * (1.0 - ba) + b.c.xyz * (1.0 - sa) + sa * ba * m, 0.0);
        let sk = s.k / s.c.w;
        o.k = sk * sa * (1.0 - ba) + b.k * (1.0 - sa) + sa * ba * blend_black(mode, b.k / ba, sk);
    }
    o.c.w = sa + ba * (1.0 - sa);
    return o;
}

fn inside(r: vec4i, x: i32, y: i32) -> bool {
    return x >= r.x && y >= r.y && x < r.x + r.z && y < r.y + r.w;
}
fn veil_at(x: i32, y: i32) -> f32 {
    if (p.flags & 4u) == 0u { return 1.0; }
    let v = veil[u32((y - p.veil.y) * p.veil.z + x - p.veil.x)];
    return f32(v & 255u) * f32(v >> 8u) / 65025.0;
}
fn source(i: u32, x: i32, y: i32) -> Px {
    var o: Px;
    if p.fmt == 0u {
        o.c = src[i];
        if (p.flags & 2u) != 0u { o.k = src_k[i]; }
        return o;
    }
    if p.fmt == 1u {
        o.c = p.color;
        o.k = p.black;
        return o;
    }
    if !inside(p.src, x, y) { return o; }
    let n = u32((y - p.src.y) * p.src.z + x - p.src.x);
    var c: vec4f;
    if p.fmt == 2u {
        let v = raw[n];
        c = vec4f(f32(v & 255u), f32(v >> 8u & 255u), f32(v >> 16u & 255u), f32(v >> 24u));
    } else if p.fmt == 3u {
        let a = raw[n * 2u];
        let b = raw[n * 2u + 1u];
        c = vec4f(f32(a & 65535u), f32(a >> 16u), f32(b & 65535u), f32(b >> 16u)) / 257.0;
    } else {
        c = vec4f(bitcast<f32>(raw[n * 4u]), bitcast<f32>(raw[n * 4u + 1u]), bitcast<f32>(raw[n * 4u + 2u]), bitcast<f32>(raw[n * 4u + 3u]));
    }
    var k = 255.0;
    if p.koff != 0u { k = bitcast<f32>(raw[p.koff + n]); }
    if p.fmt == 5u {
        o.c = c;
        o.k = k;
        return o;
    }
    let a = c.w / 255.0;
    o.c = vec4f(c.xyz * (a / 255.0), a);
    o.k = k * (a / 255.0);
    return o;
}

// ---- Korrekturen ----

fn rem(a: f32, b: f32) -> f32 {
    return a - b * floor(a / b);
}
fn rgb_to_hsl(c: vec3f) -> vec3f {
    let x = hi3(c);
    let n = lo3(c);
    let l = (x + n) / 2.0;
    let d = x - n;
    if d < 1e-6 { return vec3f(0.0, 0.0, l); }
    var s = d / (x + n);
    if l > 0.5 { s = d / (2.0 - x - n); }
    var h: f32;
    if x == c.x {
        h = (c.y - c.z) / d + select(0.0, 6.0, c.y < c.z);
    } else if x == c.y {
        h = (c.z - c.x) / d + 2.0;
    } else {
        h = (c.x - c.y) / d + 4.0;
    }
    return vec3f(h * 60.0, s, l);
}
fn hsl_part(n: f32, h: f32, l: f32, a: f32) -> f32 {
    let k = rem(n + rem(h, 360.0) / 30.0, 12.0);
    return l - a * clamp(min(k - 3.0, 9.0 - k), -1.0, 1.0);
}
fn hsl_to_rgb(h: vec3f) -> vec3f {
    let s = clamp(h.y, 0.0, 1.0);
    let l = clamp(h.z, 0.0, 1.0);
    let a = s * min(l, 1.0 - l);
    return vec3f(hsl_part(0.0, h.x, l, a), hsl_part(8.0, h.x, l, a), hsl_part(4.0, h.x, l, a));
}
fn light(l: f32, d: f32) -> f32 {
    if d >= 0.0 { return l + (1.0 - l) * d; }
    return l * (1.0 + d);
}
fn lut(ch: u32, v: f32) -> f32 {
    let x = max(v, 0.0) * 255.0;
    let i = min(u32(x), 254u);
    let a = tab[ch * 256u + i];
    return a + (tab[ch * 256u + i + 1u] - a) * (x - f32(i));
}
fn map_luma(o: u32, l: f32) -> vec3f {
    let x = clamp(l, 0.0, 1.0) * 255.0;
    let i = min(u32(x), 254u);
    let at = o + i * 3u;
    let a = vec3f(tab[at], tab[at + 1u], tab[at + 2u]);
    let b = vec3f(tab[at + 3u], tab[at + 4u], tab[at + 5u]);
    return a + (b - a) * (x - f32(i));
}
fn enc(v: f32) -> f32 {
    if v <= 0.0031308 { return v * 12.92; }
    return 1.055 * pow(v, 1.0 / 2.4) - 0.055;
}
fn dec(v: f32) -> f32 {
    if v <= 0.04045 { return v / 12.92; }
    return pow((v + 0.055) / 1.055, 2.4);
}
fn expose(v: f32) -> f32 {
    return enc(pow(max(dec(v) * tab[0] + tab[1], 0.0), tab[2]));
}
fn range_weight(i: u32, c: vec3f) -> f32 {
    let mx = hi3(c);
    let mn = lo3(c);
    let md = c.x + c.y + c.z - mx - mn;
    switch i {
        case 0u: { return select(0.0, mx - md, c.x == mx); }
        case 1u: { return select(0.0, md - mn, c.z == mn); }
        case 2u: { return select(0.0, mx - md, c.y == mx); }
        case 3u: { return select(0.0, md - mn, c.x == mn); }
        case 4u: { return select(0.0, mx - md, c.z == mx); }
        case 5u: { return select(0.0, md - mn, c.y == mn); }
        case 6u: { return select(0.0, mn * 2.0 - 1.0, mn > 0.5); }
        case 7u: { return 1.0 - (abs(mx - 0.5) + abs(mn - 0.5)); }
        default: { return select(0.0, 1.0 - mx * 2.0, mx < 0.5); }
    }
}
fn black_white(c: vec3f) -> f32 {
    var v = array<f32, 3>(c.x, c.y, c.z);
    var id = array<u32, 3>(0u, 1u, 2u);
    // Absteigend; Gleiches behält seine Reihenfolge.
    for (var i = 1u; i < 3u; i++) {
        for (var j = i; j > 0u; j--) {
            if v[id[j]] > v[id[j - 1u]] {
                let t = id[j];
                id[j] = id[j - 1u];
                id[j - 1u] = t;
            }
        }
    }
    let mx = v[id[0]];
    let md = v[id[1]];
    let mn = v[id[2]];
    let a = min(id[0], id[1]);
    let b = max(id[0], id[1]);
    var sec = 5u;
    if a == 0u && b == 1u { sec = 1u; }
    if a == 1u && b == 2u { sec = 3u; }
    return clamp(mn + (md - mn) * tab[sec] / 100.0 + (mx - md) * tab[id[0] * 2u] / 100.0, 0.0, 1.0);
}
fn direct(c: vec3f) -> vec3f {
    switch p.adj {
        case 4u: {
            let s = sat(c);
            let l = lum(c);
            let skin = select(1.0, 0.6, c.x > c.y && c.y > c.z);
            let v = tab[0] / 100.0;
            let k = (1.0 + v * (1.0 - s) * select(1.0, skin, v > 0.0)) * (1.0 + tab[1] / 100.0);
            return l + (c - l) * k;
        }
        case 5u: {
            var h = rgb_to_hsl(c);
            if tab[0] > 0.5 {
                return hsl_to_rgb(vec3f(rem(tab[1], 360.0), clamp((tab[2] + 100.0) / 200.0, 0.0, 1.0), light(h.z, tab[3] / 100.0)));
            }
            var d = vec3f(tab[1], tab[2], tab[3]);
            if h.y > 0.0 {
                for (var i = 0u; i < 6u; i++) {
                    let o = 4u + i * 3u;
                    let dist = abs(rem(h.x - f32(i) * 60.0 + 540.0, 360.0) - 180.0);
                    let w = clamp(1.0 - (dist - 15.0) / 30.0, 0.0, 1.0);
                    d += vec3f(tab[o], tab[o + 1u], tab[o + 2u] * h.y) * w;
                }
            }
            let ds = d.y / 100.0;
            h.x += d.x;
            h.y = clamp(h.y * (1.0 + ds * select(1.0, 2.0, ds >= 0.0)), 0.0, 1.0);
            h.z = light(h.z, clamp(d.z / 100.0, -1.0, 1.0));
            return hsl_to_rgb(h);
        }
        case 6u: {
            let l = lum(c);
            let sh = clamp((0.333 - l) / 0.25 + 0.5, 0.0, 1.0) * 0.7;
            let hi = clamp((l - 0.667) / 0.25 + 0.5, 0.0, 1.0) * 0.7;
            let mid = clamp((l - 0.333) / 0.25 + 0.5, 0.0, 1.0) * clamp((0.667 - l) / 0.25 + 0.5, 0.0, 1.0) * 0.7;
            let add = vec3f(tab[0], tab[1], tab[2]) * sh + vec3f(tab[3], tab[4], tab[5]) * mid + vec3f(tab[6], tab[7], tab[8]) * hi;
            let o = clamp(c + add / 100.0, vec3f(0.0), vec3f(1.0));
            if tab[9] > 0.5 { return set_lum(o, l); }
            return o;
        }
        case 7u: {
            let g = black_white(c);
            if tab[6] > 0.5 { return hsl_to_rgb(vec3f(tab[7], tab[8], g)); }
            return vec3f(g);
        }
        case 8u: {
            let d = tab[3];
            let o = c * (1.0 - d) + c * vec3f(tab[0], tab[1], tab[2]) * d;
            if tab[4] > 0.5 { return set_lum(o, lum(c)); }
            return o;
        }
        case 9u: {
            var o: vec3f;
            for (var i = 0u; i < 3u; i++) {
                o[i] = (tab[i * 4u] * c.x + tab[i * 4u + 1u] * c.y + tab[i * 4u + 2u] * c.z + tab[i * 4u + 3u]) / 100.0;
            }
            if tab[12] > 0.5 { return vec3f(o.x); }
            return o;
        }
        case 10u: {
            var o = c;
            let ink = 1.0 - c;
            for (var i = 0u; i < 9u; i++) {
                let r = vec4f(tab[i * 4u], tab[i * 4u + 1u], tab[i * 4u + 2u], tab[i * 4u + 3u]) / 100.0;
                let d = (r.xyz + r.w) * select(ink, vec3f(1.0), tab[36] > 0.5);
                o -= clamp(d, -ink, 1.0 - ink) * clamp(range_weight(i, c), 0.0, 1.0);
            }
            return o;
        }
        case 11u: {
            let n = u32(tab[0]);
            let g = clamp(c, vec3f(0.0), vec3f(1.0)) * f32(n - 1u);
            let i = min(vec3u(g), vec3u(n - 2u));
            let f = g - vec3f(i);
            var o = vec3f(0.0);
            for (var k = 0u; k < 8u; k++) {
                let a = vec3u(k & 1u, k >> 1u & 1u, k >> 2u & 1u);
                let w = select(1.0 - f, f, a == vec3u(1u));
                let q = i + a;
                let at = 1u + (q.x + q.y * n + q.z * n * n) * 3u;
                o += vec3f(tab[at], tab[at + 1u], tab[at + 2u]) * w.x * w.y * w.z;
            }
            return clamp(o, vec3f(0.0), vec3f(1.0));
        }
        case 12u: { return vec3f(select(0.0, 1.0, lum(c) * 255.0 >= tab[0])); }
        default: { return c; }
    }
}
fn inner(c: vec3f) -> vec3f {
    switch p.adj {
        case 1u: { return vec3f(lut(0u, c.x), lut(1u, c.y), lut(2u, c.z)); }
        case 2u: { return map_luma(0u, lum(c)); }
        case 3u: { return vec3f(expose(c.x), expose(c.y), expose(c.z)); }
        default: { return clamp(direct(c), vec3f(0.0), vec3f(1.0)); }
    }
}
fn correct(c: vec3f) -> vec3f {
    if p.wrap == 1u { return wide_to_lab(inner(lab_to_wide(c))); }
    if p.wrap == 2u { return vec3f(lum(inner(c))); }
    return inner(c);
}
fn correct_ink(c: vec3f, k: f32) -> Px {
    var o: Px;
    if p.wrap == 0u {
        let all = c * k;
        switch p.adj {
            case 1u: { return Px(vec4f(correct(c), 0.0), lut(3u, k)); }
            case 2u: { return Px(vec4f(map_luma(0u, lum(c) * k), 0.0), map_luma(768u, lum(c) * k).x); }
            case 12u: { return Px(vec4f(1.0), direct(all).x); }
            case 7u: {
                if tab[6] > 0.5 { return Px(vec4f(correct(all), 0.0), 1.0); }
                return Px(vec4f(1.0), clamp(direct(all).x, 0.0, 1.0));
            }
            case 10u: {
                var q = c;
                var kk = 1.0 - k;
                let whole = tab[36] > 0.5;
                for (var i = 0u; i < 9u; i++) {
                    let r = vec4f(tab[i * 4u], tab[i * 4u + 1u], tab[i * 4u + 2u], tab[i * 4u + 3u]) / 100.0;
                    let w = clamp(range_weight(i, all), 0.0, 1.0);
                    let ink = 1.0 - q;
                    q -= clamp(r.xyz * select(ink, vec3f(1.0), whole), -ink, 1.0 - ink) * w;
                    kk += clamp(r.w * select(kk, 1.0, whole), -kk, 1.0 - kk) * w;
                }
                return Px(vec4f(q, 0.0), 1.0 - kk);
            }
            default: {}
        }
    }
    return Px(vec4f(correct(c), 0.0), k);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= u32(p.block.z) || id.y >= u32(p.block.w) { return; }
    let i = id.y * u32(p.block.z) + id.x;
    let x = p.block.x + i32(id.x);
    let y = p.block.y + i32(id.y);
    let ink = (p.flags & 2u) != 0u;
    var b: Px;
    b.c = dst[i];
    if ink { b.k = dst_k[i]; }
    switch p.kind {
        case 0u: { b = Px(vec4f(0.0), 0.0); }
        case 1u: { b = source(i, x, y); }
        case 2u: { b = over(b, source(i, x, y), p.k * veil_at(x, y), p.mode, x, y); }
        case 3u: {
            let s = source(i, x, y);
            let m = veil_at(x, y) * p.k;
            b.c += (s.c - b.c) * m;
            b.k += (s.k - b.k) * m;
        }
        case 4u: {
            let v = veil_at(x, y);
            b.c *= v;
            b.k *= v;
        }
        case 5u: {
            if x < p.rect.x || y < p.rect.y || x >= p.rect.z || y >= p.rect.w { b = Px(vec4f(0.0), 0.0); }
        }
        case 6u: {
            if x >= p.rect.x && y >= p.rect.y && x < p.rect.z && y < p.rect.w { b = Px(p.color, p.black); }
        }
        case 7u: {
            let a = b.c.w;
            let k = p.k * veil_at(x, y);
            if a <= 0.0 || k <= 0.0 { return; }
            let cb = b.c.xyz / a;
            var n: vec3f;
            if ink {
                let kb = b.k / a;
                let r = correct_ink(cb, kb);
                n = r.c.xyz;
                var kn = r.k;
                if p.mode > 0u { kn = blend_black(p.mode, kb, kn); }
                b.k = (kb + (kn - kb) * k) * a;
            } else {
                n = correct(cb);
            }
            if p.mode > 0u { n = mix_mode(p.mode, cb, n); }
            b.c = vec4f((cb + (n - cb) * k) * a, a);
        }
        case 8u: {
            let a = b.c.w;
            let s = source(i, x, y);
            if a <= 0.0 || s.c.w <= 0.0 { return; }
            let o = over(Px(vec4f(b.c.xyz / a, 1.0), b.k / a), s, p.k, p.mode, x, y);
            b = Px(vec4f(o.c.xyz * a, a), o.k * a);
        }
        default: {}
    }
    dst[i] = b.c;
    if ink { dst_k[i] = b.k; }
}

@group(0) @binding(8) var<storage, read_write> result: array<u32>;

fn byte(v: f32) -> u32 {
    return u32(clamp(v + 0.5, 0.0, 255.0));
}
@compute @workgroup_size(8, 8)
fn pack(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= u32(p.block.z) || id.y >= u32(p.block.w) { return; }
    let i = id.y * u32(p.block.z) + id.x;
    let ink = (p.flags & 2u) != 0u;
    let s = src[i];
    var c = vec4f(0.0);
    var k = 0.0;
    if s.w > 0.0 {
        let q = 255.0 / s.w;
        c = vec4f(s.xyz * q, min(s.w * 255.0, 255.0));
        if ink { k = src_k[i] * q; }
    }
    let n = select(1u, 4u, p.out == 1u) + select(0u, 1u, ink);
    if p.out == 0u {
        result[i * n] = byte(c.x) | byte(c.y) << 8u | byte(c.z) << 16u | byte(c.w) << 24u;
        if ink { result[i * n + 1u] = byte(k); }
    } else {
        result[i * n] = bitcast<u32>(c.x);
        result[i * n + 1u] = bitcast<u32>(c.y);
        result[i * n + 2u] = bitcast<u32>(c.z);
        result[i * n + 3u] = bitcast<u32>(c.w);
        if ink { result[i * n + 4u] = bitcast<u32>(k); }
    }
}
