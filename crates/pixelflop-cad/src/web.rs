//! GLB und USD für Webseiten, Spiele und Render-Programme; GLB auch lesen.
//!
//! Beide Formate rechnen mit y nach oben: GLB in Metern, USD hier in Zentimetern, der üblichen Vorgabe.

use crate::Error;
use crate::io::Part;
use crate::math::*;
use crate::skin::Finish;
use crate::solid::Solid;
use crate::step::Piece;
use pixelflop_core::io::zip;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// Mehr Dreiecke nimmt eine Datei nicht auf; schützt vor vielfach verwendeten Netzen.
const MOST: usize = 8_000_000;

fn linear(c: u8) -> f64 {
    let c = c as f64 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}
fn srgb(c: f64) -> u8 {
    let c = c.clamp(0.0, 1.0);
    ((if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }) * 255.0).round() as u8
}
fn rough(f: &Finish) -> f64 {
    (1.0 - f.gloss as f64).clamp(0.02, 1.0)
}
/// Ganz durchsichtig wäre unsichtbar, Glas behält deshalb einen Rest.
fn opacity(f: &Finish) -> f64 {
    (1.0 - 0.85 * f.clear as f64).clamp(0.05, 1.0)
}
/// Von „z nach oben“ in Millimetern zu „y nach oben“ in der Einheit der Datei.
fn turned(p: V3, k: f64) -> [f32; 3] {
    [(p[0] * k) as f32, (p[2] * k) as f32, (-p[1] * k) as f32]
}
/// Ecken mit eigener Normale und die Dreiecke dazu.
struct Net {
    at: Vec<[f32; 3]>,
    normal: Vec<[f32; 3]>,
    tris: Vec<[u32; 3]>,
    min: [f32; 3],
    max: [f32; 3],
}
fn net(s: &Solid, k: f64) -> Net {
    let mut seen: HashMap<(u32, [i32; 3]), u32> = HashMap::new();
    let mut n = Net { at: vec![], normal: vec![], tris: vec![], min: [f32::MAX; 3], max: [f32::MIN; 3] };
    for (t, ns) in s.tris.iter().zip(s.normals()) {
        let t = [0, 1, 2].map(|e| {
            let m = unit(ns[e]);
            let id = (t[e], m.map(|c| (c * 1000.0).round() as i32));
            *seen.entry(id).or_insert_with(|| {
                let p = turned(s.verts[t[e] as usize], k);
                (0..3).for_each(|i| (n.min[i], n.max[i]) = (n.min[i].min(p[i]), n.max[i].max(p[i])));
                n.at.push(p);
                n.normal.push(turned(m, 1.0));
                n.at.len() as u32 - 1
            })
        });
        n.tris.push(t);
    }
    n
}

// ---- GLB schreiben ----

pub fn glb(parts: &[Part]) -> Result<Vec<u8>, Error> {
    let mut bin: Vec<u8> = vec![];
    let (mut views, mut acc, mut meshes, mut nodes, mut mats): (Vec<Value>, Vec<Value>, Vec<Value>, Vec<Value>, Vec<Value>) = Default::default();
    for (i, p) in parts.iter().enumerate() {
        let n = net(&p.solid, 0.001);
        let mut view = |b: Vec<u8>, target: u32| {
            views.push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": b.len(), "target": target}));
            bin.extend(b);
            views.len() - 1
        };
        let bytes = |v: &[[f32; 3]]| v.iter().flatten().flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>();
        let at = view(bytes(&n.at), 34962);
        let normal = view(bytes(&n.normal), 34962);
        let index = view(n.tris.iter().flatten().flat_map(|c| c.to_le_bytes()).collect(), 34963);
        let a = acc.len();
        acc.push(json!({"bufferView": at, "componentType": 5126, "count": n.at.len(), "type": "VEC3", "min": n.min, "max": n.max}));
        acc.push(json!({"bufferView": normal, "componentType": 5126, "count": n.at.len(), "type": "VEC3"}));
        acc.push(json!({"bufferView": index, "componentType": 5125, "count": n.tris.len() * 3, "type": "SCALAR"}));
        let [r, g, b] = p.color.map(linear);
        let f = &p.finish;
        let mut m = json!({"name": p.name, "pbrMetallicRoughness": {"baseColorFactor": [r, g, b, opacity(f)], "metallicFactor": if f.metal { 1.0 } else { 0.0 }, "roughnessFactor": rough(f)}});
        if f.clear > 0.0 {
            m["alphaMode"] = "BLEND".into();
        }
        if p.solid.is_open() {
            m["doubleSided"] = true.into();
        }
        mats.push(m);
        meshes.push(json!({"name": p.name, "primitives": [{"attributes": {"POSITION": a, "NORMAL": a + 1}, "indices": a + 2, "material": i, "mode": 4}]}));
        nodes.push(json!({"name": p.name, "mesh": i}));
    }
    let all: Vec<usize> = (0..nodes.len()).collect();
    let j = json!({
        "asset": {"version": "2.0", "generator": "PixelFlop"},
        "scene": 0,
        "scenes": [{"nodes": all}],
        "nodes": nodes, "meshes": meshes, "materials": mats, "accessors": acc, "bufferViews": views,
        "buffers": [{"byteLength": bin.len()}],
    });
    let mut j = j.to_string().into_bytes();
    j.resize(j.len().next_multiple_of(4), b' ');
    bin.resize(bin.len().next_multiple_of(4), 0);
    let size = |n: usize| u32::try_from(n).map(u32::to_le_bytes).map_err(|_| Error::Format);
    let mut o = b"glTF\x02\0\0\0".to_vec();
    o.extend(size(28 + j.len() + bin.len())?);
    o.extend(size(j.len())?);
    o.extend(b"JSON");
    o.extend(j);
    o.extend(size(bin.len())?);
    o.extend(b"BIN\0");
    o.extend(bin);
    Ok(o)
}

// ---- GLB lesen ----

type M4 = [[f64; 4]; 4];
const ONE: M4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
fn times(a: &M4, b: &M4) -> M4 {
    [0, 1, 2, 3].map(|r| [0, 1, 2, 3].map(|c| (0..4).map(|k| a[r][k] * b[k][c]).sum()))
}
fn numbers<const N: usize>(v: &Value) -> Option<[f64; N]> {
    let a: Vec<f64> = v.as_array()?.iter().map(Value::as_f64).collect::<Option<_>>()?;
    a.try_into().ok()
}
fn place(n: &Value) -> M4 {
    if let Some(m) = numbers::<16>(&n["matrix"]) {
        // Steht spaltenweise in der Datei.
        return [0, 1, 2, 3].map(|r| [0, 1, 2, 3].map(|c| m[c * 4 + r]));
    }
    let t = numbers::<3>(&n["translation"]).unwrap_or_default();
    let s = numbers::<3>(&n["scale"]).unwrap_or([1.0; 3]);
    let [x, y, z, w] = numbers::<4>(&n["rotation"]).unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let r = [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ];
    let mut m = ONE;
    for i in 0..3 {
        (0..3).for_each(|c| m[i][c] = r[i][c] * s[c]);
        m[i][3] = t[i];
    }
    m
}
struct File<'a> {
    j: Value,
    bin: &'a [u8],
}
impl File<'_> {
    fn list(&self, name: &str) -> &[Value] {
        self.j[name].as_array().map_or(&[], Vec::as_slice)
    }
    /// Zahlen eines Eintrags, `n` je Stelle.
    fn read(&self, id: &Value, n: usize) -> Option<Vec<f64>> {
        let int = |v: &Value| v.as_u64().and_then(|v| usize::try_from(v).ok());
        let a = self.list("accessors").get(int(id)?)?;
        let count = int(&a["count"])?;
        if a["type"].as_str()? != ["", "SCALAR", "VEC2", "VEC3"][n] || a.get("sparse").is_some() || count > MOST * 3 {
            return None;
        }
        let v = self.list("bufferViews").get(int(&a["bufferView"])?)?;
        if v["buffer"].as_u64()? != 0 {
            return None;
        }
        let (kind, norm) = (a["componentType"].as_u64()?, a["normalized"].as_bool().unwrap_or(false));
        let size = match kind {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return None,
        };
        let start = int(&v["byteOffset"]).unwrap_or(0);
        let data = self.bin.get(start..start.checked_add(int(&v["byteLength"])?)?)?;
        let data = data.get(int(&a["byteOffset"]).unwrap_or(0)..)?;
        let step = int(&v["byteStride"]).unwrap_or(size * n).max(size * n);
        if count > 0 && (count - 1).checked_mul(step)?.checked_add(size * n)? > data.len() {
            return None;
        }
        let one = |d: &[u8]| match kind {
            5120 => { let v = d[0] as i8 as f64; if norm { (v / 127.0).max(-1.0) } else { v } }
            5121 => d[0] as f64 / if norm { 255.0 } else { 1.0 },
            5122 => { let v = i16::from_le_bytes([d[0], d[1]]) as f64; if norm { (v / 32767.0).max(-1.0) } else { v } }
            5123 => u16::from_le_bytes([d[0], d[1]]) as f64 / if norm { 65535.0 } else { 1.0 },
            5125 => u32::from_le_bytes([d[0], d[1], d[2], d[3]]) as f64,
            _ => f32::from_le_bytes([d[0], d[1], d[2], d[3]]) as f64,
        };
        Some((0..count).flat_map(|i| (0..n).map(move |c| i * step + c * size)).map(|o| one(&data[o..])).collect())
    }
    /// Ecken und Dreiecke eines Netzteils; Punkte und Linien ergeben nichts.
    fn soup(&self, p: &Value) -> Option<(Vec<V3>, Vec<[u32; 3]>)> {
        let mode = p["mode"].as_u64().unwrap_or(4);
        if mode < 4 {
            return Some((vec![], vec![]));
        }
        let v: Vec<V3> = self.read(&p["attributes"]["POSITION"], 3)?.as_chunks::<3>().0.to_vec();
        let i: Vec<u32> = match p.get("indices") {
            Some(i) => self.read(i, 1)?.into_iter().map(|i| i as u32).collect(),
            None => (0..v.len() as u32).collect(),
        };
        if i.iter().any(|i| *i as usize >= v.len()) || !v.iter().flatten().all(|c| c.is_finite()) {
            return None;
        }
        let t = match mode {
            5 => i.windows(3).enumerate().map(|(k, w)| if k % 2 == 0 { [w[0], w[1], w[2]] } else { [w[1], w[0], w[2]] }).collect(),
            6 => (1..i.len().max(2) - 1).map(|k| [i[0], i[k], i[k + 1]]).collect(),
            _ => i.as_chunks::<3>().0.to_vec(),
        };
        Some((v, t))
    }
    fn look(&self, p: &Value) -> Option<([u8; 3], Finish)> {
        let m = self.list("materials").get(p["material"].as_u64()? as usize)?;
        let b = &m["pbrMetallicRoughness"];
        let c = numbers::<4>(&b["baseColorFactor"]).unwrap_or([1.0; 4]);
        let n = |v: &Value| v.as_f64().unwrap_or(1.0).clamp(0.0, 1.0);
        let clear = if m["alphaMode"] == "BLEND" { ((1.0 - c[3]) / 0.85).clamp(0.0, 1.0) } else { 0.0 };
        Some(([srgb(c[0]), srgb(c[1]), srgb(c[2])], Finish { gloss: (1.0 - n(&b["roughnessFactor"])) as f32, metal: n(&b["metallicFactor"]) > 0.5, clear: clear as f32 }))
    }
}
fn open(d: &[u8]) -> Option<File<'_>> {
    let int = |i: usize| d.get(i..i + 4)?.try_into().ok().map(u32::from_le_bytes);
    if !d.starts_with(b"glTF") || int(4)? != 2 {
        return None;
    }
    let (mut at, mut j, mut bin): (usize, Option<Value>, &[u8]) = (12, None, &[]);
    while let (Some(n), Some(kind)) = (int(at), d.get(at + 4..at + 8)) {
        let b = d.get(at + 8..(at + 8).checked_add(n as usize)?)?;
        match kind {
            b"JSON" if j.is_none() => j = serde_json::from_slice(b).ok(),
            b"BIN\0" if bin.is_empty() => bin = b,
            _ => {}
        }
        at += 8 + (n as usize).next_multiple_of(4);
    }
    Some(File { j: j?, bin })
}
/// Körper einer GLB-Datei, jeder mit Name, Farbe und Oberfläche. Bilder auf den Flächen bleiben weg.
pub fn read_glb(d: &[u8], feat: u32) -> Result<Vec<(Piece, Option<Finish>)>, Error> {
    let f = open(d).ok_or(Error::Damaged)?;
    let needs: Vec<&str> = f.list("extensionsRequired").iter().filter_map(Value::as_str).collect();
    if needs.iter().any(|n| n.contains("draco") || n.contains("meshopt")) {
        return Err(Error::Squeezed);
    }
    let nodes = f.list("nodes");
    let kids = |v: &Value| v.as_array().into_iter().flatten().filter_map(Value::as_u64).map(|i| i as usize).filter(|i| *i < nodes.len()).collect::<Vec<_>>();
    let scene = f.list("scenes").get(f.j["scene"].as_u64().unwrap_or(0) as usize);
    let roots = scene.map(|s| kids(&s["nodes"])).unwrap_or_else(|| {
        let below: HashSet<usize> = nodes.iter().flat_map(|n| kids(&n["children"])).collect();
        (0..nodes.len()).filter(|i| !below.contains(i)).collect()
    });
    let mut todo: Vec<(usize, M4)> = roots.into_iter().rev().map(|i| (i, ONE)).collect();
    let (mut been, mut count, mut out) = (HashSet::new(), 0, vec![]);
    while let Some((i, up)) = todo.pop() {
        // In einer gültigen Datei hat jeder Knoten nur einen Weg nach oben.
        if !been.insert(i) {
            continue;
        }
        let m = times(&up, &place(&nodes[i]));
        todo.extend(kids(&nodes[i]["children"]).into_iter().rev().map(|k| (k, m)));
        let Some(mesh) = nodes[i]["mesh"].as_u64().and_then(|n| f.list("meshes").get(n as usize)) else { continue };
        let flip = {
            let r = |i: usize| [m[i][0], m[i][1], m[i][2]];
            dot(r(0), cross(r(1), r(2))) < 0.0
        };
        // Teile mit gleichem Aussehen gehören zusammen.
        let mut groups: Vec<(Option<([u8; 3], Finish)>, Vec<V3>, Vec<[u32; 3]>)> = vec![];
        for p in mesh["primitives"].as_array().into_iter().flatten() {
            let (v, t) = f.soup(p).ok_or(Error::Damaged)?;
            count += t.len();
            if count > MOST {
                return Err(Error::Format);
            }
            if t.is_empty() {
                continue;
            }
            let look = f.look(p);
            let g = match groups.iter().position(|g| g.0 == look) {
                Some(g) => g,
                None => {
                    groups.push((look, vec![], vec![]));
                    groups.len() - 1
                }
            };
            let base = groups[g].1.len() as u32;
            groups[g].1.extend(v.iter().map(|p| {
                let q = [0, 1, 2].map(|r| (m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3]) * 1000.0);
                [q[0], -q[2], q[1]]
            }));
            groups[g].2.extend(t.iter().map(|t| if flip { [t[1], t[0], t[2]] } else { *t }.map(|i| i + base)));
        }
        let text = |v: &Value| v["name"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
        let name = text(&nodes[i]).or_else(|| text(mesh)).unwrap_or_default();
        let mut add = |look: Option<([u8; 3], Finish)>, solid: Solid, mended: bool| out.push((Piece { name: name.clone(), solid, color: look.map(|l| l.0), mended }, look.map(|l| l.1)));
        if groups.len() > 1 {
            // Verschieden gefärbte Teile bleiben getrennt, wenn jeder für sich geschlossen ist.
            let own: Option<Vec<Solid>> = groups.iter().map(|g| Solid::from_soup(g.1.clone(), g.2.clone(), feat).ok()).collect();
            if let Some(own) = own {
                own.into_iter().zip(&groups).for_each(|(s, g)| add(g.0, s, false));
                continue;
            }
        }
        let Some(look) = groups.first().map(|g| g.0) else { continue };
        let (mut v, mut t) = (vec![], vec![]);
        for g in groups {
            let base = v.len() as u32;
            v.extend(g.1);
            t.extend(g.2.iter().map(|t| t.map(|i| i + base)));
        }
        let (s, mended) = crate::io::closed(v, t, feat)?;
        add(look, s, mended);
    }
    if out.is_empty() { Err(Error::Empty) } else { Ok(out) }
}

// ---- USD schreiben ----

/// Name, wie ihn USD erlaubt: Buchstaben, Ziffern und Unterstriche, jeder nur einmal.
fn word(s: &str, taken: &mut HashSet<String>) -> String {
    let mut o = String::new();
    for c in s.trim().chars() {
        match c {
            'ä' => o += "ae",
            'ö' => o += "oe",
            'ü' => o += "ue",
            'Ä' => o += "Ae",
            'Ö' => o += "Oe",
            'Ü' => o += "Ue",
            'ß' => o += "ss",
            c if c.is_ascii_alphanumeric() => o.push(c),
            _ => o.push('_'),
        }
    }
    if !o.starts_with(|c: char| c.is_ascii_alphabetic()) {
        o.insert_str(0, "Body_");
    }
    let mut n = o.clone();
    for i in 2.. {
        if taken.insert(n.to_lowercase()) {
            break;
        }
        n = format!("{o}_{i}");
    }
    n
}
fn row<T>(o: &mut String, v: &[T], f: impl Fn(&mut String, &T)) {
    o.push('[');
    for (i, x) in v.iter().enumerate() {
        if i > 0 {
            o.push_str(", ");
        }
        f(o, x);
    }
    o.push(']');
}
/// Lesbare Fassung (`.usda`).
pub fn usda(parts: &[Part]) -> String {
    let v3 = |o: &mut String, v: &[f32; 3]| _ = write!(o, "({}, {}, {})", v[0], v[1], v[2]);
    let mut taken = HashSet::from(["materials".to_string()]);
    let mut o = String::from("#usda 1.0\n(\n    defaultPrim = \"Model\"\n    metersPerUnit = 0.01\n    upAxis = \"Y\"\n)\n\ndef Xform \"Model\" (\n    kind = \"component\"\n)\n{\n");
    let names: Vec<String> = parts.iter().map(|p| word(&p.name, &mut taken)).collect();
    for (p, name) in parts.iter().zip(&names) {
        let n = net(&p.solid, 0.1);
        let _ = write!(o, "    def Mesh \"{name}\" (\n        prepend apiSchemas = [\"MaterialBindingAPI\"]\n    )\n    {{\n        uniform bool doubleSided = {}\n        float3[] extent = [", u8::from(p.solid.is_open()));
        v3(&mut o, &n.min);
        o += ", ";
        v3(&mut o, &n.max);
        o += "]\n        int[] faceVertexCounts = ";
        row(&mut o, &n.tris, |o, _| o.push('3'));
        o += "\n        int[] faceVertexIndices = ";
        row(&mut o, n.tris.as_flattened(), |o, i| _ = write!(o, "{i}"));
        o += "\n        rel material:binding = </Model/Materials/";
        o += name;
        o += ">\n        normal3f[] normals = ";
        row(&mut o, &n.normal, v3);
        o += " (\n            interpolation = \"vertex\"\n        )\n        point3f[] points = ";
        row(&mut o, &n.at, v3);
        let [r, g, b] = p.color.map(linear);
        let _ = write!(o, "\n        color3f[] primvars:displayColor = [({r:.5}, {g:.5}, {b:.5})]\n        uniform token subdivisionScheme = \"none\"\n    }}\n\n");
    }
    o += "    def Scope \"Materials\"\n    {\n";
    for (p, name) in parts.iter().zip(&names) {
        let [r, g, b] = p.color.map(linear);
        let f = &p.finish;
        let _ = write!(
            o,
            "        def Material \"{name}\"\n        {{\n            token outputs:surface.connect = </Model/Materials/{name}/Surface.outputs:surface>\n\n            def Shader \"Surface\"\n            {{\n                uniform token info:id = \"UsdPreviewSurface\"\n                color3f inputs:diffuseColor = ({r:.5}, {g:.5}, {b:.5})\n                float inputs:metallic = {}\n                float inputs:opacity = {:.3}\n                float inputs:roughness = {:.3}\n                token outputs:surface\n            }}\n        }}\n",
            u8::from(f.metal),
            opacity(f),
            rough(f)
        );
    }
    o += "    }\n}\n";
    o
}
/// Paket für Telefone und Brillen: dieselbe Beschreibung, ungepackt und an 64 Byte ausgerichtet.
pub fn usdz(parts: &[Part]) -> Result<Vec<u8>, Error> {
    zip::aligned(&[("model.usda".into(), usda(parts).into_bytes(), false)], 64).map_err(|_| Error::Format)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};
    use crate::model::Model;
    use std::sync::Arc;

    fn two() -> Vec<Part> {
        let s = Arc::new(primitive(Prim::Tube, [20.0, 10.0, 7.0], &Frame::XY, 1).unwrap());
        let b = Arc::new(primitive(Prim::Box, [5.0, 6.0, 8.0], &Frame::XY.shifted(30.0), 2).unwrap());
        vec![
            Part { name: "Rohr & Co".into(), solid: s, color: [200, 10, 10], finish: Finish { gloss: 0.8, metal: true, clear: 0.0 } },
            Part { name: "Würfel".into(), solid: b, color: [1, 200, 3], finish: Finish { gloss: 0.5, metal: false, clear: 0.6 } },
        ]
    }

    #[test]
    fn glb_comes_back() {
        let parts = two();
        let d = glb(&parts).unwrap();
        assert_eq!(d.len() % 4, 0);
        assert_eq!(u32::from_le_bytes(d[8..12].try_into().unwrap()) as usize, d.len());
        let r = read_glb(&d, 9).unwrap();
        assert_eq!(r.len(), 2);
        for ((p, f), q) in r.iter().zip(&parts) {
            assert!(!p.mended && p.name == q.name && p.color == Some(q.color));
            let (a, b) = (p.solid.mass().volume, q.solid.mass().volume);
            assert!((a - b).abs() < 1e-3 * b, "{a} {b}");
            let (a, b) = (p.solid.bounds(), q.solid.bounds());
            assert!((0..3).all(|i| (a.min[i] - b.min[i]).abs() < 1e-3 && (a.max[i] - b.max[i]).abs() < 1e-3), "{a:?} {b:?}");
            let f = f.unwrap();
            assert!((f.gloss - q.finish.gloss).abs() < 1e-3 && f.metal == q.finish.metal && (f.clear - q.finish.clear).abs() < 1e-3);
        }
        let mut m = Model::default();
        assert!(!crate::io::import(&mut m, &d, "glb").unwrap());
        assert_eq!(m.steps.len(), 2);
    }
    /// Verschachtelte, gespiegelte und gedrehte Knoten, Streifen und kleine Zahlen.
    #[test]
    fn glb_of_others() {
        // Ein Würfel mit Kantenlänge 1 m als 16-Bit-Zahlen mit Abstand 8.
        let mut bin: Vec<u8> = vec![];
        for i in 0..8u16 {
            for c in [i & 1, i >> 1 & 1, i >> 2 & 1, 0] {
                bin.extend((c * 65535).to_le_bytes());
            }
        }
        bin.extend([0u8, 2, 1, 1, 2, 3, 4, 5, 6, 5, 7, 6, 0, 1, 4, 1, 5, 4, 2, 6, 3, 3, 6, 7, 0, 4, 2, 2, 4, 6, 1, 3, 5, 3, 7, 5]);
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let j = |ext: &str| {
            json!({
                "asset": {"version": "2.0"}, "extensionsRequired": [ext], "scene": 0, "scenes": [{"nodes": [0]}],
                "nodes": [{"children": [1, 2, 0], "scale": [0.01, 0.01, 0.01]}, {"mesh": 0, "name": "A", "scale": [-1, 1, 1], "translation": [0, 0, 5]}, {"mesh": 0, "rotation": [0, h, 0, h]}],
                "meshes": [{"name": "Netz", "primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
                "accessors": [{"bufferView": 0, "componentType": 5123, "normalized": true, "count": 8, "type": "VEC3"}, {"bufferView": 1, "componentType": 5121, "count": 36, "type": "SCALAR"}],
                "bufferViews": [{"buffer": 0, "byteLength": 64, "byteStride": 8}, {"buffer": 0, "byteOffset": 64, "byteLength": 36}], "buffers": [{"byteLength": 100}],
            })
        };
        let pack = |j: Value, bin: &[u8]| {
            let mut t = j.to_string().into_bytes();
            t.resize(t.len().next_multiple_of(4), b' ');
            let mut o = b"glTF\x02\0\0\0\0\0\0\0".to_vec();
            o.extend((t.len() as u32).to_le_bytes());
            o.extend(b"JSON");
            o.extend(t);
            o.extend((bin.len() as u32).to_le_bytes());
            o.extend(b"BIN\0");
            o.extend(bin);
            o
        };
        let r = read_glb(&pack(j("KHR_mesh_quantization"), &bin), 1).unwrap();
        assert_eq!(r.iter().map(|p| p.0.name.as_str()).collect::<Vec<_>>(), ["A", "Netz"]);
        for p in &r {
            assert!((p.0.solid.mass().volume - 1000.0).abs() < 1e-3 && !p.0.mended, "{}", p.0.solid.mass().volume);
        }
        // y zeigt dort nach oben, hier ist das z; nach vorn (+z) wird zu -y.
        let b = r[0].0.solid.bounds();
        assert!((b.min[0] + 10.0).abs() < 1e-6 && (b.min[1] + 60.0).abs() < 1e-6 && (b.max[2] - 10.0).abs() < 1e-6, "{b:?}");
        assert_eq!(read_glb(&pack(j("KHR_draco_mesh_compression"), &bin), 1).err(), Some(Error::Squeezed));
        assert_eq!(read_glb(&pack(j("x"), &bin[..90]), 1).err(), Some(Error::Damaged));
        assert_eq!(read_glb(b"glTF", 1).err(), Some(Error::Damaged));
        // Abgeschnittene Dateien dürfen nichts umwerfen.
        let d = glb(&two()).unwrap();
        for n in (0..d.len()).step_by(97) {
            let _ = read_glb(&d[..n], 1);
        }
    }
    #[test]
    fn usd_is_well_formed() {
        let mut parts = two();
        parts.push(Part { name: "würfel".into(), solid: parts[1].solid.clone(), color: [0; 3], finish: Default::default() });
        parts.push(Part { name: "3 Teile".into(), solid: parts[1].solid.clone(), color: [0; 3], finish: Default::default() });
        let t = usda(&parts);
        for n in ["Rohr___Co", "Wuerfel", "wuerfel_2", "Body_3_Teile"] {
            assert!(t.contains(&format!("def Mesh \"{n}\"")) && t.contains(&format!("def Material \"{n}\"")), "{n}");
        }
        assert_eq!(t.matches('{').count(), t.matches('}').count());
        assert_eq!(t.matches('(').count(), t.matches(')').count());
        let z = usdz(&parts).unwrap();
        let at = 30 + u16::from_le_bytes([z[26], z[27]]) as usize + u16::from_le_bytes([z[28], z[29]]) as usize;
        assert!(at % 64 == 0 && z[at..].starts_with(b"#usda 1.0"));
        assert_eq!(zip::Archive::open(&z).unwrap().get("model.usda").unwrap(), t.into_bytes());
    }
}
