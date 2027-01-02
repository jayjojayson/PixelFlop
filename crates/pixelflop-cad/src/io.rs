//! Lesen und Schreiben: STL, OBJ und 3MF für den Druck, GLB und USD zum Zeigen, STEP für andere CAD-Programme, SVG und DXF für Skizzen, dazu das eigene Format.

use crate::Error;
use crate::extra::Version;
use crate::math::*;
use crate::model::{Blob, Kind, Model, State};
use crate::region::from_lines;
use crate::refs::{BodyId, PlaneRef};
use crate::sketch::{Shape, Sketch};
use crate::skin::Finish;
use crate::solid::{Face, Solid};
use pixelflop_core::io::zip;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;

/// Endung der Modelle.
pub const EXT: &str = pixelflop_core::io::OWN_3D[0];
/// Formate, die Körper aufnehmen.
pub const OUT: [&str; 8] = ["stl", "3mf", "obj", "ply", "step", "glb", "usdz", "usda"];
pub const IN: [&str; 19] = ["stl", "3mf", "obj", "ply", "off", "glb", "step", "stp", "iges", "igs", "brep", "brp", "fcstd", "pcd", "xyz", "pts", "asc", "emn", "kicad_pcb"];

/// Körper zum Ausgeben: Name, Netz, Farbe und Oberfläche.
pub struct Part {
    pub name: String,
    pub solid: Arc<Solid>,
    pub color: [u8; 3],
    pub finish: Finish,
}

pub fn write(parts: &[Part], ext: &str) -> Result<Vec<u8>, Error> {
    if parts.is_empty() {
        return Err(Error::Empty);
    }
    // Zum Drucken braucht es Volumen; offene Flächen bleiben draußen.
    let full: Vec<Part>;
    let parts = if matches!(ext, "stl" | "stla" | "3mf") && parts.iter().any(|p| p.solid.is_open()) {
        full = parts.iter().filter(|p| !p.solid.is_open()).map(|p| Part { name: p.name.clone(), solid: p.solid.clone(), color: p.color, finish: p.finish }).collect();
        if full.is_empty() {
            return Err(Error::OpenSheet);
        }
        &full
    } else {
        parts
    };
    match ext {
        "stl" => Ok(stl(parts)),
        "stla" => Ok(stl_text(parts).into_bytes()),
        "obj" => Ok(obj(parts).into_bytes()),
        "ply" => Ok(ply(parts)),
        "3mf" => threemf(parts),
        "glb" => crate::web::glb(parts),
        "usdz" => crate::web::usdz(parts),
        "usda" => Ok(crate::web::usda(parts).into_bytes()),
        "step" | "stp" => crate::step::write(parts),
        _ => Err(Error::Format),
    }
}
pub(crate) fn stl(parts: &[Part]) -> Vec<u8> {
    let n: usize = parts.iter().map(|p| p.solid.tris.len()).sum();
    let mut o = vec![0u8; 80];
    o[..18].copy_from_slice(b"PixelFlop 3D (mm) ");
    o.extend((n as u32).to_le_bytes());
    for s in parts.iter().map(|p| &p.solid) {
        for i in 0..s.tris.len() {
            for v in std::iter::once(s.tri_normal(i)).chain(s.tri(i)) {
                v.iter().for_each(|c| o.extend((*c as f32).to_le_bytes()));
            }
            o.extend([0, 0]);
        }
    }
    o
}
fn stl_text(parts: &[Part]) -> String {
    let mut o = String::new();
    for p in parts {
        let name = p.name.replace(['\n', '\r'], " ");
        _ = writeln!(o, "solid {name}");
        for i in 0..p.solid.tris.len() {
            let n = p.solid.tri_normal(i);
            _ = writeln!(o, "facet normal {} {} {}\nouter loop", n[0] as f32, n[1] as f32, n[2] as f32);
            p.solid.tri(i).iter().for_each(|v| _ = writeln!(o, "vertex {} {} {}", v[0] as f32, v[1] as f32, v[2] as f32));
            o.push_str("endloop\nendfacet\n");
        }
        _ = writeln!(o, "endsolid {name}");
    }
    o
}
fn obj(parts: &[Part]) -> String {
    let mut o = String::from("# PixelFlop, mm\n");
    let mut base = 1;
    for p in parts {
        _ = writeln!(o, "o {}", p.name.replace(char::is_whitespace, "_"));
        p.solid.verts.iter().for_each(|v| _ = writeln!(o, "v {} {} {}", v[0] as f32, v[1] as f32, v[2] as f32));
        p.solid.tris.iter().for_each(|t| _ = writeln!(o, "f {} {} {}", t[0] + base, t[1] + base, t[2] + base));
        base += p.solid.verts.len() as u32;
    }
    o
}
fn ply(parts: &[Part]) -> Vec<u8> {
    let (v, t): (usize, usize) = parts.iter().fold((0, 0), |s, p| (s.0 + p.solid.verts.len(), s.1 + p.solid.tris.len()));
    let mut o = format!("ply\nformat binary_little_endian 1.0\ncomment PixelFlop, mm\nelement vertex {v}\nproperty float x\nproperty float y\nproperty float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nelement face {t}\nproperty list uchar int vertex_indices\nend_header\n").into_bytes();
    for p in parts {
        for v in &p.solid.verts {
            v.iter().for_each(|c| o.extend((*c as f32).to_le_bytes()));
            o.extend(p.color);
        }
    }
    let mut base = 0;
    for p in parts {
        for t in &p.solid.tris {
            o.push(3);
            t.iter().for_each(|i| o.extend(((i + base) as i32).to_le_bytes()));
        }
        base += p.solid.verts.len() as u32;
    }
    o
}
fn threemf(parts: &[Part]) -> Result<Vec<u8>, Error> {
    let mut m = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<model unit=\"millimeter\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n<metadata name=\"Application\">PixelFlop</metadata>\n<resources>\n<basematerials id=\"1\">\n");
    for p in parts {
        _ = writeln!(m, "<base name=\"{}\" displaycolor=\"#{:02X}{:02X}{:02X}\"/>", zip::esc(&p.name), p.color[0], p.color[1], p.color[2]);
    }
    m.push_str("</basematerials>\n");
    for (i, p) in parts.iter().enumerate() {
        _ = writeln!(m, "<object id=\"{}\" type=\"model\" name=\"{}\" pid=\"1\" pindex=\"{i}\"><mesh><vertices>", i + 2, zip::esc(&p.name));
        p.solid.verts.iter().for_each(|v| _ = writeln!(m, "<vertex x=\"{}\" y=\"{}\" z=\"{}\"/>", crate::expr::show(v[0]), crate::expr::show(v[1]), crate::expr::show(v[2])));
        m.push_str("</vertices><triangles>\n");
        p.solid.tris.iter().for_each(|t| _ = writeln!(m, "<triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>", t[0], t[1], t[2]));
        m.push_str("</triangles></mesh></object>\n");
    }
    m.push_str("</resources>\n<build>\n");
    (0..parts.len()).for_each(|i| _ = writeln!(m, "<item objectid=\"{}\"/>", i + 2));
    m.push_str("</build>\n</model>\n");
    let types = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/></Types>";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Target=\"/3D/3dmodel.model\" Id=\"rel0\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/></Relationships>";
    zip::write(&[("[Content_Types].xml".into(), types.into(), true), ("_rels/.rels".into(), rels.into(), true), ("3D/3dmodel.model".into(), m.into_bytes(), true)]).map_err(|e| Error::File(e.message(false)))
}

/// Legt die Körper einer Datei als Schritte in ein Modell. Das Ergebnis sagt, ob Lücken geschlossen oder Flächen angenähert wurden.
pub fn import(m: &mut Model, data: &[u8], ext: &str) -> Result<bool, Error> {
    // Der nächste Schritt bekommt die übernächste Nummer, davor kommt die seines Netzes.
    let feat = m.next + 2;
    if crate::cloud::EXT.contains(&ext) || ext == "ply" {
        let r = crate::cloud::read(data, ext)?;
        if r.t.is_empty() {
            let c = r.cloud()?;
            // Scanner liefern oft Meter.
            let b = c.bounds().size();
            let k = if b[0].max(b[1]).max(b[2]) < 8.0 { 1000.0 } else { 1.0 };
            let edge = c.fits() * k;
            let blob = m.id();
            m.blobs.insert(blob, Blob::Cloud(Arc::new(c)));
            m.push(Kind::Cloud { blob, k: k.into(), edge: edge.into(), tol: (edge * 0.05).into(), smooth: (edge * 0.3).into() });
            return Ok(false);
        }
    }
    if ext == "glb" {
        let list = crate::web::read_glb(data, feat)?;
        let mut fixed = false;
        for (p, f) in list {
            fixed |= p.mended;
            let id = piece(m, p);
            if let Some(f) = f {
                let l = m.look_mut(id);
                (l.gloss, l.metal, l.clear) = (Some(f.gloss), Some(f.metal), Some(f.clear));
            }
        }
        return Ok(fixed);
    }
    let list = match ext {
        "emn" => return board(m, crate::ecad::idf(data, None)?),
        "kicad_pcb" => return board(m, crate::ecad::kicad(data)?),
        "step" | "stp" => crate::step::read(data, feat)?,
        "iges" | "igs" => crate::step::iges(data, feat)?,
        "brep" | "brp" => crate::step::brep(data, feat)?,
        "fcstd" => crate::step::fcstd(data, feat)?,
        _ => {
            let (solid, mended) = read(data, ext, feat)?;
            vec![crate::step::Piece { name: String::new(), solid, color: None, mended }]
        }
    };
    let mut fixed = false;
    for p in list {
        fixed |= p.mended;
        piece(m, p);
    }
    Ok(fixed)
}
/// Legt einen Körper samt Name und Farbe als Schritt an.
fn piece(m: &mut Model, mut p: crate::step::Piece) -> BodyId {
    let blob = m.id();
    p.solid.faces.iter_mut().for_each(|f| f.name.feat = blob + 1);
    m.blobs.insert(blob, Blob::Mesh(Arc::new(p.solid)));
    let id = BodyId(m.push(Kind::Mesh { blob }), 0);
    if !p.name.is_empty() || p.color.is_some() {
        let l = m.look_mut(id);
        (l.name, l.color) = (p.name, p.color);
    }
    id
}

/// Legt eine Leiterplatte mit ihren Bauteilen als Schritte in ein Modell.
pub fn board(m: &mut Model, b: crate::ecad::Board) -> Result<bool, Error> {
    for (i, p) in b.solids()?.into_iter().enumerate() {
        let blob = m.id();
        let mut s = p.solid;
        s.faces.iter_mut().for_each(|f| f.name.feat = blob + 1);
        m.blobs.insert(blob, Blob::Mesh(Arc::new(s)));
        let id = m.push(Kind::Mesh { blob });
        let l = m.look_mut(BodyId(id, 0));
        if i == 0 {
            l.dress(crate::ecad::MATERIAL);
        }
        (l.name, l.color) = (p.name, p.color);
    }
    Ok(false)
}

type Soup = (Vec<V3>, Vec<[u32; 3]>);
/// Liest ein Netz. Kleine Löcher werden geschlossen; das zweite Ergebnis sagt, ob das nötig war.
pub fn read(data: &[u8], ext: &str, feat: u32) -> Result<(Solid, bool), Error> {
    let (v, t) = match ext {
        "stl" => read_stl(data),
        "obj" => read_obj(&String::from_utf8_lossy(data)),
        "3mf" => read_3mf(data)?,
        "ply" => crate::cloud::read(data, ext).map(|r| Some((r.v, r.t)))?,
        "off" => read_off(&String::from_utf8_lossy(data)),
        _ => return Err(Error::Format),
    }
    .ok_or(Error::Damaged)?;
    closed(v, t, feat)
}
/// Körper aus einem Netz, notfalls mit geschlossenen Löchern.
pub(crate) fn closed(v: Vec<V3>, t: Vec<[u32; 3]>, feat: u32) -> Result<(Solid, bool), Error> {
    match Solid::from_soup(v.clone(), t.clone(), feat) {
        Ok(s) => Ok((s, false)),
        Err(Error::Empty) => Err(Error::Damaged),
        Err(_) => {
            let (v, t) = mend(v, t);
            Solid::from_soup(v, t, feat).map(|s| (s, true))
        }
    }
}
fn read_off(s: &str) -> Option<Soup> {
    let mut w = s.lines().map(|l| l.split('#').next().unwrap_or("")).flat_map(str::split_ascii_whitespace);
    let kind = w.next()?;
    if !kind.ends_with("OFF") {
        return None;
    }
    // Manche Dateien schreiben die erste Zahl direkt hinter die Kennung in eine eigene Zeile, andere Farben hinter jede Ecke.
    let (n, m) = (w.next()?.parse::<usize>().ok()?, w.next()?.parse::<usize>().ok()?);
    w.next()?;
    let extra = usize::from(kind.contains('N')) * 3 + usize::from(kind.contains('C')) * 4;
    let mut v = vec![];
    for _ in 0..n {
        let mut p = [0.0; 3];
        for c in &mut p {
            *c = w.next()?.parse().ok()?;
        }
        v.push(p);
        (0..extra).for_each(|_| _ = w.next());
    }
    // Farben hinter einer Fläche stehen in derselben Zeile, deshalb zählt hier die Zeile.
    let rows = s.lines().map(|l| l.split('#').next().unwrap_or("").trim()).filter(|l| !l.is_empty());
    let rows: Vec<&str> = rows.collect();
    let mut t = vec![];
    for l in &rows[rows.len().checked_sub(m)?..] {
        let i: Vec<u32> = l.split_ascii_whitespace().map_while(|w| w.parse().ok()).collect();
        let r = i.get(1..=*i.first()? as usize)?;
        t.extend((1..r.len().max(2) - 1).map(|k| [r[0], r[k], r[k + 1]]));
    }
    t.iter().flatten().all(|i| (*i as usize) < n).then_some((v, t))
}
fn read_stl(d: &[u8]) -> Option<Soup> {
    let n = d.get(80..84).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let (mut v, mut t) = (vec![], vec![]);
    if let Some(n) = n.filter(|n| d.len() >= 84 + n.saturating_mul(50) && (*n > 0 || !d.starts_with(b"solid"))) {
        for c in d[84..].chunks_exact(50).take(n) {
            let f = |i: usize| f32::from_le_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]]) as f64;
            let b = v.len() as u32;
            v.extend((0..3).map(|k| [f(12 + k * 12), f(16 + k * 12), f(20 + k * 12)]));
            t.push([b, b + 1, b + 2]);
        }
    } else {
        let s = String::from_utf8_lossy(d);
        for l in s.lines().filter_map(|l| l.trim().strip_prefix("vertex")) {
            let p: Vec<f64> = l.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            v.push([*p.first()?, *p.get(1)?, *p.get(2)?]);
        }
        t.extend((0..v.len() as u32 / 3).map(|i| [3 * i, 3 * i + 1, 3 * i + 2]));
    }
    v.iter().flatten().all(|c| c.is_finite()).then_some((v, t))
}
fn read_obj(s: &str) -> Option<Soup> {
    let (mut v, mut t): Soup = (vec![], vec![]);
    for l in s.lines() {
        let mut w = l.split_whitespace();
        match w.next() {
            Some("v") => {
                let p: Vec<f64> = w.filter_map(|x| x.parse().ok()).collect();
                v.push([*p.first()?, *p.get(1)?, *p.get(2)?]);
            }
            Some("f") => {
                let f: Vec<u32> = w
                    .map(|x| {
                        let i: i64 = x.split('/').next()?.parse().ok()?;
                        let i = if i < 0 { v.len() as i64 + i } else { i - 1 };
                        (i >= 0 && (i as usize) < v.len()).then_some(i as u32)
                    })
                    .collect::<Option<_>>()?;
                (1..f.len().max(2) - 1).for_each(|k| t.push([f[0], f[k], f[k + 1]]));
            }
            _ => {}
        }
    }
    Some((v, t))
}
fn read_3mf(d: &[u8]) -> Result<Option<Soup>, Error> {
    let z = zip::Archive::open(d).map_err(|_| Error::Damaged)?;
    let main = z.names().find(|n| n.eq_ignore_ascii_case("3D/3dmodel.model")).or_else(|| z.names().find(|n| n.ends_with(".model"))).ok_or(Error::Damaged)?.to_string();
    let text = |n: &str| z.get(n.trim_start_matches('/')).map(|b| String::from_utf8_lossy(&b).into_owned());
    // Teile dürfen in eigenen Dateien liegen, deshalb gehört der Dateiname zur Nummer.
    let files: Vec<(String, String)> = z.names().filter(|n| n.ends_with(".model")).map(|n| n.to_string()).collect::<Vec<_>>().into_iter().filter_map(|n| text(&n).map(|t| (n, t))).collect();
    let docs: Vec<(String, roxmltree::Document)> = files.iter().map(|(n, t)| roxmltree::Document::parse(t).map(|d| (n.clone(), d))).collect::<Result<_, _>>().map_err(|_| Error::Damaged)?;
    let doc = |n: &str| docs.iter().find(|d| d.0 == n).map(|d| &d.1);
    fn matrix(s: Option<&str>) -> Map {
        let v: Vec<f64> = s.unwrap_or("").split_whitespace().filter_map(|x| x.parse().ok()).collect();
        if v.len() == 12 { Map { c: [[v[0], v[1], v[2]], [v[3], v[4], v[5]], [v[6], v[7], v[8]]], t: [v[9], v[10], v[11]] } } else { Map::ONE }
    }
    fn walk(get: &[(String, roxmltree::Document)], file: &str, id: &str, m: &Map, deep: usize, out: &mut Soup) -> Option<()> {
        let d = &get.iter().find(|d| d.0 == file)?.1;
        let o = d.descendants().find(|n| n.has_tag_name_local("object") && n.attribute("id") == Some(id))?;
        if deep > 16 {
            return None;
        }
        let base = out.0.len() as u32;
        for n in o.descendants() {
            let num = |a: &str| n.attribute(a).and_then(|v| v.parse::<f64>().ok());
            match n.tag_name().name() {
                "vertex" => out.0.push(m.at([num("x")?, num("y")?, num("z")?])),
                "triangle" => {
                    let mut t = [num("v1")? as u32 + base, num("v2")? as u32 + base, num("v3")? as u32 + base];
                    if m.det() < 0.0 {
                        t.swap(1, 2);
                    }
                    out.1.push(t);
                }
                "component" => {
                    let path = n.attributes().find(|a| a.name() == "path").map_or(file.to_string(), |a| a.value().trim_start_matches('/').into());
                    walk(get, &path, n.attribute("objectid")?, &matrix(n.attribute("transform")).then(m), deep + 1, out)?;
                }
                _ => {}
            }
        }
        Some(())
    }
    let d = doc(&main).ok_or(Error::Damaged)?;
    let unit = match d.root_element().attribute("unit") {
        Some("micron") => 0.001,
        Some("centimeter") => 10.0,
        Some("meter") => 1000.0,
        Some("inch") => 25.4,
        Some("foot") => 304.8,
        _ => 1.0,
    };
    let mut out = (vec![], vec![]);
    for i in d.descendants().filter(|n| n.has_tag_name_local("item")) {
        let m = matrix(i.attribute("transform")).then(&Map::scale([unit; 3], [0.0; 3]));
        let path = i.attributes().find(|a| a.name() == "path").map_or(main.clone(), |a| a.value().trim_start_matches('/').into());
        walk(&docs, &path, i.attribute("objectid").unwrap_or(""), &m, 0, &mut out).ok_or(Error::Damaged)?;
    }
    if out.1.iter().flatten().any(|i| *i as usize >= out.0.len()) {
        return Err(Error::Damaged);
    }
    Ok(Some(out))
}
trait Local {
    fn has_tag_name_local(&self, n: &str) -> bool;
}
impl Local for roxmltree::Node<'_, '_> {
    fn has_tag_name_local(&self, n: &str) -> bool {
        self.is_element() && self.tag_name().name() == n
    }
}
/// Verbindet fast gleiche Ecken, wirft doppelte Dreiecke weg und schließt Löcher.
/// Dreht Dreiecke um, die gegen ihre Nachbarn laufen; je Stück entscheidet die Mehrheit.
pub(crate) fn align(t: &mut [[u32; 3]]) {
    let mut on: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
    for (i, t) in t.iter().enumerate() {
        (0..3).for_each(|k| on.entry((t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]))).or_default().push(i as u32));
    }
    let mut seen = vec![false; t.len()];
    for s in 0..t.len() {
        if seen[s] {
            continue;
        }
        seen[s] = true;
        let (mut list, mut k, mut turned) = (vec![s], 0, vec![]);
        while k < list.len() {
            let c = t[list[k]];
            for e in 0..3 {
                let (a, b) = (c[e], c[(e + 1) % 3]);
                // Nur eindeutige Nachbarn verraten die richtige Seite.
                if let Some(l) = on.get(&(a.min(b), a.max(b))).filter(|l| l.len() == 2) {
                    let j = l.iter().copied().find(|j| *j as usize != list[k]).unwrap_or(l[0]) as usize;
                    if !seen[j] {
                        seen[j] = true;
                        if (0..3).any(|x| (t[j][x], t[j][(x + 1) % 3]) == (a, b)) {
                            t[j].swap(1, 2);
                            turned.push(j);
                        }
                        list.push(j);
                    }
                }
            }
            k += 1;
        }
        if turned.len() * 2 > list.len() {
            list.iter().for_each(|i| t[*i].swap(1, 2));
        }
    }
}
pub(crate) fn mend(v: Vec<V3>, t: Vec<[u32; 3]>) -> Soup {
    let size = len(Bounds::of(v.iter().copied()).size()).max(1e-9);
    let g = size * 1e-5;
    let mut seen: HashMap<[i64; 3], u32> = HashMap::new();
    let mut verts: Vec<V3> = vec![];
    let to: Vec<u32> = v
        .iter()
        .map(|p| {
            *seen.entry(p.map(|c| (c / g).round() as i64)).or_insert_with(|| {
                verts.push(*p);
                verts.len() as u32 - 1
            })
        })
        .collect();
    let mut half: HashMap<(u32, u32), u32> = HashMap::new();
    let mut tris: Vec<[u32; 3]> = vec![];
    let mut t: Vec<[u32; 3]> = t.iter().map(|t| t.map(|i| to[i as usize])).collect();
    align(&mut t);
    for t in t {
        let e = |k: usize| (t[k], t[(k + 1) % 3]);
        // Eine Kante darf in jeder Richtung nur einmal vorkommen.
        if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] || (0..3).any(|k| half.contains_key(&e(k))) {
            continue;
        }
        (0..3).for_each(|k| _ = half.insert(e(k), 0));
        tris.push(t);
    }
    for l in crate::offset::rim(&tris) {
        if l.len() == 3 {
            tris.push([l[2], l[1], l[0]]);
            continue;
        }
        let c = mul(l.iter().fold([0.0; 3], |s, i| add(s, verts[*i as usize])), 1.0 / l.len() as f64);
        let m = verts.len() as u32;
        verts.push(c);
        (0..l.len()).for_each(|k| tris.push([l[(k + 1) % l.len()], l[k], m]));
    }
    (verts, tris)
}

/// Linien einer SVG- oder DXF-Datei, in Millimetern und mit y nach oben.
pub fn read_lines(data: &[u8], ext: &str) -> Result<Vec<(Vec<V2>, bool)>, Error> {
    let l = match ext {
        "svg" => svg_lines(data)?,
        "dxf" => dxf_lines(&String::from_utf8_lossy(data)),
        _ => return Err(Error::Format),
    };
    if l.is_empty() { Err(Error::Damaged) } else { Ok(l) }
}
pub fn read_sketch(data: &[u8], ext: &str, on: PlaneRef) -> Result<Sketch, Error> {
    Ok(from_lines(on, &read_lines(data, ext)?))
}
fn svg_lines(data: &[u8]) -> Result<Vec<(Vec<V2>, bool)>, Error> {
    use resvg::usvg::{self, tiny_skia_path::PathSegment as S};
    let tree = usvg::Tree::from_data(data, &usvg::Options::default(), &usvg::Resolvers::default()).map_err(|_| Error::Damaged)?;
    // 96 Bildpunkte sind ein Zoll.
    let k = 25.4 / 96.0;
    let h = tree.size().height() as f64;
    let mut out: Vec<(Vec<V2>, bool)> = vec![];
    fn walk(g: &usvg::Group, f: &mut dyn FnMut(&usvg::Path)) {
        for n in g.children() {
            match n {
                usvg::Node::Group(g) => walk(g, f),
                usvg::Node::Path(p) => f(p),
                usvg::Node::Text(t) => walk(t.flattened(), f),
                usvg::Node::Image(_) => {}
            }
        }
    }
    walk(tree.root(), &mut |p| {
        let Some(path) = p.data().clone().transform(p.abs_transform()) else { return };
        let q = |p: usvg::tiny_skia_path::Point| [p.x as f64 * k, (h - p.y as f64) * k];
        let mut l: Vec<V2> = vec![];
        for s in path.segments() {
            let a = l.last().copied().unwrap_or_default();
            match s {
                S::MoveTo(p) => {
                    out.push((std::mem::take(&mut l), false));
                    l.push(q(p));
                }
                S::LineTo(p) => l.push(q(p)),
                S::QuadTo(c, p) => {
                    let (c, p) = (q(c), q(p));
                    (1..=12).for_each(|i| {
                        let t = i as f64 / 12.0;
                        l.push(lerp2(lerp2(a, c, t), lerp2(c, p, t), t));
                    });
                }
                S::CubicTo(c, d, p) => {
                    let (c, d, p) = (q(c), q(d), q(p));
                    (1..=16).for_each(|i| {
                        let t = i as f64 / 16.0;
                        let (x, y, z) = (lerp2(a, c, t), lerp2(c, d, t), lerp2(d, p, t));
                        l.push(lerp2(lerp2(x, y, t), lerp2(y, z, t), t));
                    });
                }
                S::Close => {
                    out.push((std::mem::take(&mut l), true));
                }
            }
        }
        out.push((l, false));
    });
    Ok(tidy(out))
}
fn tidy(mut v: Vec<(Vec<V2>, bool)>) -> Vec<(Vec<V2>, bool)> {
    for (l, closed) in &mut v {
        l.dedup_by(|a, b| dist2(*a, *b) < 1e-6);
        if l.len() > 3 && dist2(l[0], l[l.len() - 1]) < 1e-5 {
            l.pop();
            *closed = true;
        }
    }
    v.retain(|l| l.0.len() > 1);
    v
}
/// Linienzug, dessen Strecken Bögen sein können.
fn bulged(pts: &[V2], bulge: &[f64], closed: bool) -> Vec<V2> {
    let mut l = vec![];
    for k in 0..pts.len() {
        l.push(pts[k]);
        let q = pts[(k + 1) % pts.len()];
        if bulge[k] != 0.0 && (closed || k + 1 < pts.len()) {
            // Bogen als Tangens eines Viertels seines Winkels.
            let b = bulge[k];
            let c = add2(lerp2(pts[k], q, 0.5), mul2(perp(sub2(q, pts[k])), (1.0 - b * b) / (4.0 * b)));
            let mut a = if b > 0.0 { crate::sketch::arc_pts(c, pts[k], q) } else { crate::sketch::arc_pts(c, q, pts[k]) };
            if b < 0.0 {
                a.reverse();
            }
            l.extend(&a[1..a.len() - 1]);
        }
    }
    l
}
fn dxf_lines(s: &str) -> Vec<(Vec<V2>, bool)> {
    let mut it = s.lines().map(str::trim);
    let mut codes: Vec<(i32, &str)> = vec![];
    while let (Some(c), Some(v)) = (it.next(), it.next()) {
        codes.push((c.parse().unwrap_or(-1), v));
    }
    let unit = codes.windows(2).find(|w| w[0] == (9, "$INSUNITS")).map_or(1.0, |w| match w[1].1 {
        "1" => 25.4,
        "2" => 304.8,
        "5" => 10.0,
        "6" => 1000.0,
        _ => 1.0,
    });
    let from = codes.iter().position(|c| *c == (2, "ENTITIES")).unwrap_or(0);
    let mut out = vec![];
    let mut run: Option<(Vec<V2>, Vec<f64>, bool)> = None;
    let mut i = from;
    while i < codes.len() {
        if codes[i].0 != 0 {
            i += 1;
            continue;
        }
        let kind = codes[i].1;
        let end = (i + 1..codes.len()).find(|k| codes[*k].0 == 0).unwrap_or(codes.len());
        let list = &codes[i + 1..end];
        let num = |c: i32| list.iter().find(|x| x.0 == c).and_then(|x| x.1.parse::<f64>().ok()).unwrap_or(0.0);
        let p = |x: i32| [num(x) * unit, num(x + 10) * unit];
        match kind {
            "LINE" => out.push((vec![p(10), p(11)], false)),
            "CIRCLE" => {
                let (c, r) = (p(10), num(40) * unit);
                let n = segments(r);
                out.push(((0..n).map(|k| polar(c, r, TAU * k as f64 / n as f64)).collect(), true));
            }
            "ARC" => {
                let (c, r, a, b) = (p(10), num(40) * unit, num(50).to_radians(), num(51).to_radians());
                out.push((crate::sketch::arc_pts(c, polar(c, r, a), polar(c, r, b)), false));
            }
            "LWPOLYLINE" => {
                let (mut pts, mut bulge): (Vec<V2>, Vec<f64>) = (vec![], vec![]);
                for (c, v) in list {
                    let v: f64 = v.parse().unwrap_or(0.0);
                    match c {
                        10 => {
                            pts.push([v * unit, 0.0]);
                            bulge.push(0.0);
                        }
                        20 => _ = pts.last_mut().map(|p| p[1] = v * unit),
                        42 => _ = bulge.last_mut().map(|b| *b = v),
                        _ => {}
                    }
                }
                let closed = num(70) as i32 & 1 == 1;
                out.push((bulged(&pts, &bulge, closed), closed));
            }
            // Ältere Schreibweise: Die Ecken folgen als eigene Einträge.
            "POLYLINE" => {
                run = Some((vec![], vec![], num(70) as i32 & 1 == 1));
            }
            "VERTEX" => {
                if let Some(r) = run.as_mut().filter(|_| num(70) as i32 & 16 == 0) {
                    r.0.push(p(10));
                    r.1.push(num(42));
                }
            }
            "SEQEND" => out.extend(run.take().map(|(p, b, c)| (bulged(&p, &b, c), c))),
            _ => {}
        }
        i = end;
    }
    // Einzelne Strecken bleiben einzeln; die Skizze verbindet gemeinsame Enden über die Lage.
    tidy(out)
}

/// Skizze als DXF mit echten Kreisen und Bögen.
pub fn dxf(s: &Sketch) -> String {
    let mut o = String::from("0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1015\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n");
    for (i, c) in s.curves.iter().filter(|c| !c.1.aux) {
        match &c.shape {
            Shape::Circle { c, r } => {
                let c = s.pt(*c);
                _ = write!(o, "0\nCIRCLE\n8\n0\n10\n{}\n20\n{}\n40\n{r}\n", c[0], c[1]);
            }
            Shape::Arc { c, a, b } => {
                let (c, a, b) = (s.pt(*c), s.pt(*a), s.pt(*b));
                let w = |p: V2| angle2(sub2(p, c)).to_degrees().rem_euclid(360.0);
                _ = write!(o, "0\nARC\n8\n0\n10\n{}\n20\n{}\n40\n{}\n50\n{}\n51\n{}\n", c[0], c[1], dist2(c, a), w(a), w(b));
            }
            Shape::Line { a, b } => {
                let (a, b) = (s.pt(*a), s.pt(*b));
                _ = write!(o, "0\nLINE\n8\n0\n10\n{}\n20\n{}\n11\n{}\n21\n{}\n", a[0], a[1], b[0], b[1]);
            }
            _ => {
                let text = matches!(c.shape, Shape::Text { .. });
                for l in if text { s.text_loops(*i) } else { vec![s.trace(*i)] } {
                    _ = write!(o, "0\nLWPOLYLINE\n100\nAcDbEntity\n8\n0\n100\nAcDbPolyline\n90\n{}\n70\n{}\n", l.len(), (text || s.closed(*i)) as u8);
                    l.iter().for_each(|p| _ = write!(o, "10\n{}\n20\n{}\n", p[0], p[1]));
                }
            }
        }
    }
    o.push_str("0\nENDSEC\n0\nEOF\n");
    o
}
/// Skizze als SVG in Millimetern.
pub fn svg(s: &Sketch) -> String {
    let lines: Vec<(Vec<V2>, bool)> = s
        .curves
        .iter()
        .filter(|c| !c.1.aux)
        .flat_map(|(i, c)| if matches!(c.shape, Shape::Text { .. }) { s.text_loops(*i).into_iter().map(|l| (l, true)).collect() } else { vec![(s.trace(*i), s.closed(*i))] })
        .collect();
    let b = Bounds::of(lines.iter().flat_map(|l| l.0.iter()).map(|p| [p[0], p[1], 0.0]));
    let (w, h) = (b.size()[0] + 2.0, b.size()[1] + 2.0);
    let mut o = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w:.3}mm\" height=\"{h:.3}mm\" viewBox=\"0 0 {w:.3} {h:.3}\" fill=\"none\" stroke=\"#000\" stroke-width=\"0.2\">\n");
    for (l, closed) in lines {
        o.push_str("<path d=\"");
        for (i, p) in l.iter().enumerate() {
            _ = write!(o, "{}{:.4} {:.4}", if i == 0 { "M" } else { "L" }, p[0] - b.min[0] + 1.0, b.max[1] - p[1] + 1.0);
        }
        o.push_str(if closed { "Z\"/>\n" } else { "\"/>\n" });
    }
    o.push_str("</svg>\n");
    o
}

// Eigenes Format

#[derive(Serialize, Deserialize)]
struct Head {
    format: String,
    version: u32,
    model: Model,
}
/// 2: verknüpfte Dateien. 3: Punktwolken, Wände und Öffnungen. 4: Muster für Leder, Granit und Bau, Beschriftung, Decken, Dächer, Treppen, Einrichtung, Geschosse.
const VERSION: u32 = 4;
/// Älteste Fassung, die alles in diesem Modell kennt.
fn needs(m: &Model) -> u32 {
    let steps = m.steps.iter().map(|s| match s.kind { Kind::Cloud { .. } | Kind::Wall { .. } | Kind::Opening { .. } | Kind::Warp { .. } | Kind::Struts { .. } => 3, Kind::Slab { .. } | Kind::Roof { .. } | Kind::Stairs { .. } | Kind::Furnish { .. } => 4, Kind::Link { .. } => 2, _ => 1 }).max().unwrap_or(1);
    if m.looks.iter().filter_map(|l| l.skin.as_ref()).any(|s| s.grain.late()) || !m.notes.is_empty() || !m.storeys.is_empty() || !m.rooms.is_empty() { 4 } else { steps }
}

pub fn save(m: &Model, thumb: Option<Vec<u8>>) -> Result<Vec<u8>, Error> {
    save_all(m, thumb, &[])
}
/// Sichert ein Modell mit seinen früheren Ständen.
pub fn save_all(m: &Model, thumb: Option<Vec<u8>>, past: &[Version]) -> Result<Vec<u8>, Error> {
    let bad = |e: &dyn std::fmt::Display| Error::File(e.to_string());
    let head = Head { format: "PixelFlop 3D".into(), version: needs(m), model: m.clone() };
    let mut files = vec![("mimetype".to_string(), b"application/x-pixelflop-3d".to_vec(), false), ("model.json".into(), serde_json::to_vec_pretty(&head).map_err(|e| bad(&e))?, true)];
    if let Some(t) = thumb {
        files.push(("preview.png".into(), t, false));
    }
    // Nur was noch gebraucht wird.
    let mut blobs = std::collections::BTreeMap::new();
    for m in past.iter().map(|v| &v.model).chain([m]) {
        blobs.extend(m.used_blobs().into_iter().filter_map(|k| Some((k, m.blobs.get(&k)?))));
    }
    for (i, v) in past.iter().enumerate() {
        files.push((format!("history/{i:03}.json"), serde_json::to_vec(v).map_err(|e| bad(&e))?, true));
    }
    for (k, b) in blobs {
        match b {
            Blob::Mesh(s) => {
                let faces = serde_json::to_vec(&s.faces).map_err(|e| bad(&e))?;
                let mut d = vec![];
                [s.verts.len(), s.tris.len()].iter().for_each(|n| d.extend((*n as u32).to_le_bytes()));
                s.verts.iter().flatten().for_each(|v| d.extend(v.to_le_bytes()));
                s.tris.iter().flatten().chain(&s.of).for_each(|v| d.extend(v.to_le_bytes()));
                files.push((format!("blobs/{k}.mesh"), d, true));
                files.push((format!("blobs/{k}.json"), faces, true));
            }
            Blob::Cloud(c) => files.push((format!("blobs/{k}.points"), c.pack(), true)),
            Blob::Image(w, h, px) => {
                let mut d = vec![];
                [*w, *h].iter().for_each(|n| d.extend((*n as u32).to_le_bytes()));
                d.extend(px.iter());
                files.push((format!("blobs/{k}.rgba"), d, true));
            }
        }
    }
    zip::write(&files).map_err(|e| Error::File(e.message(false)))
}
pub fn load(data: &[u8]) -> Result<Model, Error> {
    load_all(data).map(|m| m.0)
}
/// Liest ein Modell mit seinen früheren Ständen.
pub fn load_all(data: &[u8]) -> Result<(Model, Vec<Version>), Error> {
    if !data.starts_with(b"PK") {
        return Err(Error::Foreign);
    }
    let z = zip::Archive::open(data).map_err(|_| Error::Damaged)?;
    let json = z.get("model.json").ok_or(Error::Foreign)?;
    let v: serde_json::Value = serde_json::from_slice(&json).map_err(|_| Error::Damaged)?;
    if v["version"].as_u64().is_some_and(|v| v > VERSION as u64) {
        return Err(Error::Newer);
    }
    let mut m = serde_json::from_value::<Head>(v).map_err(|_| Error::Damaged)?.model;
    for n in z.names().map(String::from).collect::<Vec<_>>() {
        let Some((id, kind)) = n.strip_prefix("blobs/").and_then(|n| n.split_once('.')) else { continue };
        let (Ok(id), Some(d)) = (id.parse::<u32>(), z.get(&n)) else { return Err(Error::Damaged) };
        let word = |i: usize| d.get(i * 4..i * 4 + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let blob = match kind {
            "rgba" => {
                let (Some(w), Some(h)) = (word(0), word(1)) else { return Err(Error::Damaged) };
                let (w, h) = (w as usize, h as usize);
                if d.len() != 8 + w.saturating_mul(h).saturating_mul(4) {
                    return Err(Error::Damaged);
                }
                Blob::Image(w, h, Arc::new(d[8..].to_vec()))
            }
            "points" => Blob::Cloud(Arc::new(crate::cloud::Cloud::unpack(&d).ok_or(Error::Damaged)?)),
            "mesh" => {
                let faces: Vec<Face> = z.get(&format!("blobs/{id}.json")).and_then(|f| serde_json::from_slice(&f).ok()).ok_or(Error::Damaged)?;
                Blob::Mesh(Arc::new(mesh(&d, faces).ok_or(Error::Damaged)?))
            }
            _ => continue,
        };
        m.blobs.insert(id, blob);
    }
    let mut names: Vec<String> = z.names().filter(|n| n.starts_with("history/")).map(String::from).collect();
    names.sort();
    // Ein unlesbarer alter Stand darf das Modell selbst nicht sperren.
    let mut past: Vec<Version> = names.iter().filter_map(|n| serde_json::from_slice(&z.get(n)?).ok()).collect();
    past.iter_mut().for_each(|v| v.model.blobs = m.blobs.clone());
    Ok((m, past))
}
fn mesh(d: &[u8], faces: Vec<Face>) -> Option<Solid> {
    let word = |i: usize| d.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (v, t) = (word(0)? as usize, word(4)? as usize);
    if d.len() != 8 + v.checked_mul(24)? + t.checked_mul(16)? {
        return None;
    }
    let verts: Vec<V3> = d[8..8 + v * 24].chunks_exact(24).map(|c| std::array::from_fn(|k| f64::from_le_bytes(std::array::from_fn(|j| c[k * 8 + j])))).collect();
    let rest: Vec<u32> = d[8 + v * 24..].chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let (tris, of) = rest.split_at(t * 3);
    if tris.iter().any(|i| *i as usize >= v) || of.iter().any(|f| *f as usize >= faces.len()) {
        return None;
    }
    Solid::from_parts(verts, tris.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(), of.to_vec(), faces).ok()
}
/// Bildvorschau einer Datei, falls sie eine enthält.
pub fn preview(data: &[u8]) -> Option<Vec<u8>> {
    zip::Archive::open(data).ok()?.get("preview.png")
}

/// Sichtbare oder ausgewählte Körper mit Namen und Farbe.
pub fn parts(m: &Model, st: &State, only: &[BodyId], name: &dyn Fn(BodyId) -> String, color: &dyn Fn(BodyId) -> [u8; 3]) -> Vec<Part> {
    st.bodies.iter().filter(|b| if only.is_empty() { !m.look(b.id).is_some_and(|l| l.hidden) } else { only.contains(&b.id) }).map(|b| Part { name: name(b.id), solid: b.solid.clone(), color: color(b.id), finish: Finish::of(m.look(b.id)) }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};
    use crate::model::{Design, Kind};

    #[test]
    fn meshes_round_trip() {
        let s = Arc::new(primitive(Prim::Tube, [20.0, 10.0, 7.0], &Frame::XY, 1).unwrap());
        let b = Arc::new(primitive(Prim::Box, [5.0, 5.0, 5.0], &Frame::XY.shifted(30.0), 2).unwrap());
        let parts = [Part { name: "Rohr & Co".into(), solid: s.clone(), color: [200, 10, 10], finish: Default::default() }, Part { name: "Würfel".into(), solid: b, color: [1, 2, 3], finish: Default::default() }];
        let want = s.mass().volume + 125.0;
        for e in ["stl", "stla", "obj", "3mf"] {
            let d = write(&parts, e).unwrap();
            let (r, fixed) = read(&d, if e == "stla" { "stl" } else { e }, 9).unwrap();
            assert!((r.mass().volume - want).abs() < 0.01 && !fixed, "{e}: {}", r.mass().volume);
            assert_eq!(r.parts(), 2);
        }
        assert_eq!(write(&parts, "stl").unwrap().len(), 84 + 50 * (s.tris.len() + 12));
        assert!(write(&parts, "ply").unwrap().starts_with(b"ply\n"));
        assert_eq!(read(b"kaputt", "stl", 1).unwrap_err(), Error::Damaged);
        // Ein fehlendes Dreieck wird ergänzt.
        let mut d = write(&parts[1..], "stl").unwrap();
        d.truncate(d.len() - 50);
        d[80] -= 1;
        let (r, fixed) = read(&d, "stl", 1).unwrap();
        assert!(fixed && (r.mass().volume - 125.0).abs() < 1e-3);
    }
    #[test]
    fn broken_meshes_are_repaired() {
        let b = crate::make::primitive(crate::make::Prim::Box, [10.0, 10.0, 10.0], &Frame::XY, 1).unwrap();
        let v: Vec<V3> = (0..12).flat_map(|i| b.tri(i)).collect();
        let mut t: Vec<[u32; 3]> = (0..12).map(|i| [3 * i, 3 * i + 1, 3 * i + 2]).collect();
        // Verkehrte Dreiecke, ein doppeltes und ein fehlendes.
        for i in [1, 5, 8] {
            t[i].swap(0, 1);
        }
        t.push(t[2]);
        t.remove(9);
        assert!(Solid::from_soup(v.clone(), t.clone(), 1).is_err());
        let (v, t) = mend(v, t);
        assert!((Solid::from_soup(v, t, 1).unwrap().mass().volume - 1000.0).abs() < 1e-6);
    }
    #[test]
    fn projects_and_sketches() {
        let mut d = Design::default();
        let mut s = Sketch::default();
        s.add_rect([0.0, 0.0], [30.0, 20.0]);
        s.add_circle([10.0, 10.0], 4.0);
        let id = d.add("", Kind::Sketch { sketch: s.clone() }).unwrap();
        d.add("", serde_json::from_str(&format!(r#"{{"type":"extrude","sketch":{id}}}"#)).unwrap()).unwrap();
        let mesh = read(&write(&[Part { name: "a".into(), solid: d.state().bodies[0].solid.clone(), color: [0; 3], finish: Default::default() }], "stl").unwrap(), "stl", 77).unwrap().0;
        d.edit("", |m| {
            m.blobs.insert(5, Blob::Mesh(Arc::new(mesh)));
            m.blobs.insert(6, Blob::Image(2, 1, Arc::new(vec![255; 8])));
            m.push(Kind::Mesh { blob: 5 });
        });
        let file = save(&d.model, Some(vec![1, 2])).unwrap();
        assert_eq!(preview(&file), Some(vec![1, 2]));
        let m = load(&file).unwrap();
        assert_eq!((m.steps.clone(), m.blobs.len()), (d.model.steps.clone(), 1));
        let e = Design::new(m);
        assert!(e.errors.iter().all(Option::is_none));
        assert!((e.state().bodies[1].solid.mass().volume - d.state().bodies[0].solid.mass().volume).abs() < 0.01);
        assert_eq!(load(b"x").unwrap_err(), Error::Foreign);
        assert_eq!(load(b"PK\x03\x04").unwrap_err(), Error::Damaged);
        for (text, ext) in [(dxf(&s), "dxf"), (svg(&s), "svg")] {
            let r = read_sketch(text.as_bytes(), ext, PlaneRef::Xy).unwrap().regions();
            assert_eq!(r.len(), 2, "{ext}");
            assert!((r[0].area() - (600.0 - PI * 16.0)).abs() < 0.3, "{ext} {}", r[0].area());
        }
    }
}
