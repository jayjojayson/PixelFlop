// Filter mit vielen gelesenen Punkten je Pixel und runde Pinselabdrücke.
// Dieselben Formeln wie in `pixelflop-core/src/kernel.rs` und `paint.rs`.

struct P {
    // Breite und Höhe des Bilds, erste vorhandene Quellzeile, erste Zeile im Ziel
    size: vec4<i32>,
    // Erste Zeile und Zeilenzahl dieses Durchgangs, Anzahl der Proben, Radius
    part: vec4<i32>,
    // Art, Format, Schrittweite, frei
    kind: vec4<u32>,
    a: vec4<f32>,
}
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> src: array<u32>;
@group(0) @binding(2) var<storage, read> pts: array<u32>;
@group(0) @binding(3) var<storage, read_write> dst: array<u32>;

fn load(x: i32, y: i32) -> vec4<f32> {
    let i = u32((clamp(y, 0, p.size.y - 1) - p.size.z) * p.size.x + clamp(x, 0, p.size.x - 1));
    if p.kind.y == 0u {
        let v = src[i];
        return vec4<f32>(f32(v & 255u), f32((v >> 8u) & 255u), f32((v >> 16u) & 255u), f32(v >> 24u));
    }
    return vec4<f32>(bitcast<f32>(src[i * 4u]), bitcast<f32>(src[i * 4u + 1u]), bitcast<f32>(src[i * 4u + 2u]), bitcast<f32>(src[i * 4u + 3u]));
}
fn luma(c: vec4<f32>) -> f32 {
    return (c.x * 77.0 + c.y * 150.0 + c.z * 29.0) / 256.0;
}
// Farben mit Deckkraft vormultipliziert, Deckkraft 0 bis 255.
fn tap(fx: f32, fy: f32) -> vec4<f32> {
    let g = vec2<f32>(fx - 0.5, fy - 0.5);
    let o = floor(g);
    let t = g - o;
    let i = vec2<i32>(o);
    let a = load(i.x, i.y);
    let b = load(i.x + 1, i.y);
    let c = load(i.x, i.y + 1);
    let d = load(i.x + 1, i.y + 1);
    let w = vec4<f32>((1.0 - t.x) * (1.0 - t.y), t.x * (1.0 - t.y), (1.0 - t.x) * t.y, t.x * t.y) * vec4<f32>(a.w, b.w, c.w, d.w);
    return vec4<f32>(a.xyz * w.x + b.xyz * w.y + c.xyz * w.z + d.xyz * w.w, w.x + w.y + w.z + w.w);
}
fn along(x: f32, y: f32, t: f32) -> vec2<f32> {
    let q = p.a;
    switch p.kind.w {
        case 0u: { return vec2<f32>(x + q.x * t, y + q.y * t); }
        case 1u: {
            let s = sin(q.z * t);
            let k = cos(q.z * t);
            let u = x - q.x;
            let v = y - q.y;
            return vec2<f32>(q.x + u * k - v * s, q.y + u * s + v * k);
        }
        case 2u: {
            let k = 1.0 + q.z * t;
            return vec2<f32>(q.x + (x - q.x) * k, q.y + (y - q.y) * k);
        }
        default: {
            let e = q.z + q.y * t * 3.0;
            return vec2<f32>(x + cos(e) * q.x * t, y - sin(e) * q.x * t);
        }
    }
}
fn done(c: vec3<f32>, a: f32) -> vec4<f32> {
    return clamp(vec4<f32>(c, a), vec4<f32>(0.0), vec4<f32>(255.0));
}

fn streak(x: i32, y: i32) -> vec4<f32> {
    let n = p.part.z;
    var s = vec4<f32>(0.0);
    for (var i = 0; i < n; i++) {
        var t = 0.0;
        if n > 1 {
            t = f32(i) / f32(n - 1) - 0.5;
        }
        let q = along(f32(x) + 0.5, f32(y) + 0.5, t);
        s += tap(q.x, q.y);
    }
    if s.w <= 0.0 {
        return vec4<f32>(0.0);
    }
    return done(s.xyz / s.w, s.w / f32(n));
}
fn points(x: i32, y: i32) -> vec4<f32> {
    let n = p.part.z;
    var s = vec3<f32>(0.0);
    var k = 0.0;
    var al = 0.0;
    for (var i = 0; i < n; i++) {
        let c = load(x + bitcast<i32>(pts[i * 2]), y + bitcast<i32>(pts[i * 2 + 1]));
        let l = luma(c) / 255.0;
        let l2 = l * l;
        let w = (1.0 + p.a.x * l2 * l2 * l2) * c.w;
        s += c.xyz * w;
        k += w;
        al += c.w;
    }
    if k <= 0.0 {
        return vec4<f32>(0.0);
    }
    return done(s / k, al / f32(n));
}
fn bilateral(x: i32, y: i32) -> vec4<f32> {
    let c = load(x, y);
    if c.w == 0.0 {
        return c;
    }
    let r = p.part.w;
    let step = i32(p.kind.z);
    var s = vec3<f32>(0.0);
    var n = 0.0;
    for (var dy = -r; dy <= r; dy += step) {
        for (var dx = -r; dx <= r; dx += step) {
            let q = load(x + dx, y + dy);
            let e = q.xyz - c.xyz;
            let w = exp(-f32(dx * dx + dy * dy) / p.a.x - dot(e, e) / 3.0 / p.a.y) * q.w;
            s += q.xyz * w;
            n += w;
        }
    }
    if n <= 0.0 {
        return c;
    }
    return done(s / n, c.w);
}
fn quadrants(x: i32, y: i32) -> vec4<f32> {
    let r = p.part.w;
    // Um die Mitte gerechnet bleibt die Streuung auch in einfacher Genauigkeit sauber.
    let mid = luma(load(x, y));
    var low = 3.4e38;
    var best = vec3<f32>(0.0);
    let n = f32((r + 1) * (r + 1));
    for (var q = 0; q < 4; q++) {
        let sx = (q & 1) * 2 - 1;
        let sy = (q >> 1u) * 2 - 1;
        var s = vec3<f32>(0.0);
        var m = 0.0;
        var s2 = 0.0;
        for (var j = 0; j <= r; j++) {
            for (var i = 0; i <= r; i++) {
                let c = load(x + i * sx, y + j * sy);
                let l = luma(c) - mid;
                s += c.xyz;
                m += l;
                s2 += l * l;
            }
        }
        let v = s2 / n - (m / n) * (m / n);
        if v < low * 0.9999 - 0.002 {
            low = v;
            best = s / n;
        }
    }
    return done(best, load(x, y).w);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let x = i32(id.x);
    let y = i32(id.y) + p.part.x;
    if x >= p.size.x || i32(id.y) >= p.part.y {
        return;
    }
    var c: vec4<f32>;
    switch p.kind.x {
        case 0u: { c = streak(x, y); }
        case 1u: { c = points(x, y); }
        case 2u: { c = bilateral(x, y); }
        default: { c = quadrants(x, y); }
    }
    let i = u32((y - p.size.w) * p.size.x + x);
    if p.kind.y == 0u {
        let v = vec4<u32>(c + 0.5);
        dst[i] = v.x | (v.y << 8u) | (v.z << 16u) | (v.w << 24u);
    } else {
        dst[i * 4u] = bitcast<u32>(c.x);
        dst[i * 4u + 1u] = bitcast<u32>(c.y);
        dst[i * 4u + 2u] = bitcast<u32>(c.z);
        dst[i * 4u + 3u] = bitcast<u32>(c.w);
    }
}

// Je Abdruck neun Zahlen: Mitte, Radius, Sinus, Kosinus, Rundheit, Härte, Fluss, frei.
fn num(i: i32) -> f32 {
    return bitcast<f32>(src[i]);
}
@compute @workgroup_size(8, 8)
fn dabs(@builtin(global_invocation_id) id: vec3<u32>) {
    let x = i32(id.x);
    let y = i32(id.y);
    if x >= p.size.x || y >= p.size.y {
        return;
    }
    let at = y * p.size.x + x;
    var cover = bitcast<f32>(dst[at]);
    for (var i = 0; i < p.part.z; i++) {
        let k = i * 9;
        let r = num(k + 2);
        let d0 = vec2<f32>(f32(x) + 0.5 - num(k), f32(y) + 0.5 - num(k + 1));
        let sn = num(k + 3);
        let cs = num(k + 4);
        let d = length(vec2<f32>(d0.x * cs - d0.y * sn, (d0.x * sn + d0.y * cs) / num(k + 5)));
        let edge = clamp(r - d + 0.5, 0.0, 1.0);
        let core = r * num(k + 6);
        var soft = 1.0;
        if d > core && r - core >= 0.5 {
            let t = clamp((r - d) / (r - core), 0.0, 1.0);
            soft = t * t * (3.0 - 2.0 * t);
        }
        let a = edge * soft * num(k + 7);
        if a > 0.0 {
            cover += (1.0 - cover) * a;
        }
    }
    dst[at] = bitcast<u32>(cover);
}
