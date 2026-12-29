//! Ausgabe der Baugruppe für Roboter-Simulationen: URDF mit einem Netz je Körper.
//!
//! URDF rechnet in Metern, Kilogramm und Radiant. Jedes Bauteil liegt im Ursprung des Gelenks, an dem es hängt.

use crate::Error;
use crate::asm::{Way, chain};
use crate::expr::Vars;
use crate::io::{Part, stl};
use crate::math::*;
use crate::model::{MATERIALS, Model, State};
use crate::refs::BodyId;
use crate::solid::Solid;
use pixelflop_core::io::zip;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::Arc;

/// Form, mit der ein Körper in Simulationen anstößt.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Crash {
    /// Das Netz selbst.
    #[default]
    Mesh,
    Hull,
    Box,
    Cylinder,
    Sphere,
    None,
}
impl Crash {
    pub const ALL: [Crash; 6] = [Crash::Mesh, Crash::Hull, Crash::Box, Crash::Cylinder, Crash::Sphere, Crash::None];
}
/// Umschließende Grundform als URDF-Geometrie; ohne Wert braucht es ein Netz.
fn simple(s: &Solid, c: Crash) -> Option<String> {
    let b = s.bounds();
    let (mid, size) = (b.center(), b.size());
    let place = |rpy: &str| format!("<origin xyz=\"{}\" rpy=\"{rpy}\"/>", three(mul(mid, 1e-3)));
    Some(match c {
        Crash::Box => format!("{}<geometry><box size=\"{}\"/></geometry>", place("0 0 0"), three(mul(size, 1e-3))),
        Crash::Sphere => {
            let r = s.verts.iter().map(|v| dist(*v, mid)).fold(0.0, f64::max);
            format!("{}<geometry><sphere radius=\"{}\"/></geometry>", place("0 0 0"), num(r * 1e-3))
        }
        Crash::Cylinder => {
            // Die Achse, um die der Zylinder am wenigsten Platz braucht.
            let round = |k: usize| s.verts.iter().map(|v| { let d = sub(*v, mid); (dot(d, d) - d[k] * d[k]).max(0.0).sqrt() }).fold(0.0, f64::max);
            let (k, r) = (0..3).map(|k| (k, round(k))).min_by(|a, b| (a.1 * a.1 * size[a.0]).total_cmp(&(b.1 * b.1 * size[b.0])))?;
            let turn = ["0 1.570796327 0", "1.570796327 0 0", "0 0 0"][k];
            format!("{}<geometry><cylinder radius=\"{}\" length=\"{}\"/></geometry>", place(turn), num(r * 1e-3), num(size[k] * 1e-3))
        }
        Crash::Mesh | Crash::Hull | Crash::None => return None,
    })
}
pub struct Robot {
    /// ZIP-Datei mit URDF und Netzen.
    pub data: Vec<u8>,
    pub links: usize,
    pub joints: usize,
    /// Gelenke, die eine Schleife schließen; URDF kennt nur Bäume.
    pub loops: usize,
}
/// Dichtemoment eines Körpers um den Ursprung: ∫ x·xᵀ dV, dazu Volumen und Schwerpunkt.
fn moments(s: &Solid) -> (f64, V3, [V3; 3]) {
    let (mut vol, mut c, mut m) = (0.0, [0.0; 3], [[0.0; 3]; 3]);
    for i in 0..s.tris.len() {
        let t = s.tri(i);
        let v = dot(t[0], cross(t[1], t[2])) / 6.0;
        let sum = add(add(t[0], t[1]), t[2]);
        vol += v;
        c = mad(c, sum, v / 4.0);
        for (r, row) in m.iter_mut().enumerate() {
            for (k, x) in row.iter_mut().enumerate() {
                *x += v / 20.0 * (sum[r] * sum[k] + t.iter().map(|p| p[r] * p[k]).sum::<f64>());
            }
        }
    }
    (vol, c, m)
}
/// Drehwinkel um die festen Achsen x, y, z.
pub(crate) fn rpy(m: &Map) -> V3 {
    let [x, y, z] = m.c;
    let p = (-x[2]).clamp(-1.0, 1.0).asin();
    if x[2].abs() > 1.0 - 1e-12 { [(-z[1]).atan2(y[1]), p, 0.0] } else { [y[2].atan2(z[2]), p, x[1].atan2(x[0])] }
}
fn num(v: f64) -> String {
    let s = format!("{v:.9}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}
fn three(v: V3) -> String {
    v.map(num).join(" ")
}
fn origin(m: &Map) -> String {
    format!("<origin xyz=\"{}\" rpy=\"{}\"/>", three(mul(m.t, 1e-3)), three(rpy(m)))
}
/// Namen dürfen in den Programmen, die URDF lesen, nur einfache Zeichen haben und nicht doppelt vorkommen.
struct Names(BTreeMap<String, usize>);
impl Names {
    fn take(&mut self, s: &str, or: &str) -> String {
        let s = s.replace('ä', "ae").replace('ö', "oe").replace('ü', "ue").replace('Ä', "Ae").replace('Ö', "Oe").replace('Ü', "Ue").replace('ß', "ss");
        let s: String = s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let s = s.trim_matches('_');
        let s = if s.is_empty() { or.to_string() } else { s.to_string() };
        let n = self.0.entry(s.clone()).or_default();
        *n += 1;
        let n = *n;
        if n == 1 { s } else { self.take(&format!("{s}_{n}"), or) }
    }
}
/// `bodies` sind die Körper in der Lage, in der sie gezeichnet wurden, mit Name und Farbe je Körper.
pub fn urdf(m: &Model, st: &State, vars: &Vars, title: &str, skip: &dyn Fn(BodyId) -> bool, look: &dyn Fn(BodyId) -> (String, [u8; 3], usize)) -> Result<Robot, Error> {
    let tree = chain(m, st, vars);
    let mut names = Names(BTreeMap::new());
    let title = names.take(title, "robot");
    let mut files = vec![];
    let mut o = format!("<?xml version=\"1.0\"?>\n<robot name=\"{title}\">\n");
    let mut links = 0;
    // Ein Glied mit Netzen, Masse und Trägheit; `own` führt von der gezeichneten Lage in sein eigenes System.
    let mut link = |o: &mut String, names: &mut Names, name: &str, list: &[BodyId], own: &Map| {
        links += 1;
        _ = writeln!(o, "  <link name=\"{name}\">");
        let (mut kg, mut c, mut t) = (0.0, [0.0; 3], [[0.0; 3]; 3]);
        let mut shapes = String::new();
        for b in list {
            let Some(src) = st.bodies.iter().find(|x| x.id == m.asm.source(*b)).filter(|_| !skip(*b)) else { continue };
            if src.solid.is_open() || src.solid.is_empty() {
                continue;
            }
            let s = src.solid.mapped(own, |n| n);
            let (label, color, material) = look(*b);
            let rho = MATERIALS.get(material).map_or(1.24, |m| m.2) * 1e-6;
            let (v, d, q) = moments(&s);
            kg += v * rho;
            c = mad(c, d, rho);
            (0..3).for_each(|i| t[i] = mad(t[i], q[i], rho));
            let file = format!("meshes/{}.stl", names.take(&format!("{name}_{label}"), "body"));
            let shape = |file: &str| format!("{}<geometry><mesh filename=\"{file}\" scale=\"0.001 0.001 0.001\"/></geometry>", origin(&Map::ONE));
            let mesh = shape(&file);
            let rgb = color.map(|c| num((f64::from(c) / 255.0 * 1e3).round() / 1e3)).join(" ");
            let crash = m.look(m.asm.source(*b)).map_or(Crash::Mesh, |l| l.crash);
            let hit = match crash {
                Crash::None => String::new(),
                Crash::Hull => {
                    let (v, t) = crate::solid::hull_mesh(&s.verts);
                    match Solid::from_soup(v, t, 0) {
                        Ok(h) => {
                            let file = format!("{}_hull.stl", &file[..file.len() - 4]);
                            files.push((file.clone(), stl(&[Part { name: label.clone(), solid: Arc::new(h), color, finish: Default::default() }]), true));
                            shape(&file)
                        }
                        Err(_) => mesh.clone(),
                    }
                }
                c => simple(&s, c).unwrap_or_else(|| mesh.clone()),
            };
            let hit = if hit.is_empty() { hit } else { format!("\n    <collision>{hit}</collision>") };
            _ = writeln!(shapes, "    <visual>{mesh}<material name=\"{}\"><color rgba=\"{rgb} 1\"/></material></visual>{hit}", file[7..file.len() - 4].to_string() + "_color");
            files.push((file, stl(&[Part { name: label, solid: Arc::new(s), color, finish: Default::default() }]), true));
        }
        if kg > 0.0 {
            let mid = mul(c, 1.0 / kg);
            // Auf den Schwerpunkt bezogen, von kg·mm² nach kg·m².
            let q = |i: usize, j: usize| (t[i][j] - kg * mid[i] * mid[j]) * 1e-6;
            let e = |v: f64| format!("{v:.6e}");
            let at = Map { t: mid, ..Map::ONE };
            _ = writeln!(o, "    <inertial>{}<mass value=\"{}\"/><inertia ixx=\"{}\" ixy=\"{}\" ixz=\"{}\" iyy=\"{}\" iyz=\"{}\" izz=\"{}\"/></inertial>", origin(&at), num(kg), e(q(1, 1) + q(2, 2)), e(-q(0, 1)), e(-q(0, 2)), e(q(0, 0) + q(2, 2)), e(-q(1, 2)), e(q(0, 0) + q(1, 1)));
        } else if name.ends_with("_part") {
            // Zwischenglieder brauchen für die meisten Programme eine Masse.
            o.push_str("    <inertial><mass value=\"0.001\"/><inertia ixx=\"1e-7\" ixy=\"0\" ixz=\"0\" iyy=\"1e-7\" iyz=\"0\" izz=\"1e-7\"/></inertial>\n");
        }
        o.push_str(&shapes);
        o.push_str("  </link>\n");
    };
    let mut called: BTreeMap<u32, String> = BTreeMap::new();
    for c in &m.asm.comps {
        let own = if c.name.is_empty() { m.asm.root(c.id).map_or("", |r| &r.name) } else { &c.name };
        let n = names.take(own, "part");
        called.insert(c.id, n);
    }
    let free: Vec<BodyId> = st.bodies.iter().map(|b| b.id).filter(|b| m.asm.owner(*b).is_none()).collect();
    // Mehrere Anfänge oder lose Körper hängen starr an einem gemeinsamen Grund.
    let ground = tree.roots.len() != 1 || free.iter().any(|b| !skip(*b));
    let base = names.take("base_link", "base");
    if ground {
        link(&mut o, &mut names, &base, &free, &Map::ONE);
    }
    let mut own: BTreeMap<u32, Map> = BTreeMap::new();
    for (c, at) in &tree.roots {
        link(&mut o, &mut names, &called[c], &m.asm.members(*c), &Map::ONE);
        own.insert(*c, Map::ONE);
        if ground {
            _ = writeln!(o, "  <joint name=\"{}\" type=\"fixed\">{}<parent link=\"{base}\"/><child link=\"{}\"/></joint>", names.take(&format!("{}_fixed", called[c]), "fixed"), origin(at), called[c]);
        }
    }
    // Erst alle Namen, denn ein Gelenk kann einem späteren folgen.
    let label: BTreeMap<u32, String> = tree.links.iter().filter_map(|l| m.asm.joint(l.joint)).map(|j| (j.id, names.take(&j.name, "joint"))).collect();
    let mut joints = 0;
    for l in &tree.links {
        let Some(j) = m.asm.joint(l.joint) else { continue };
        let (up, down, name) = (&called[&l.parent], &called[&l.child], &label[&l.joint]);
        let at = l.at.then(&own[&l.parent]);
        own.insert(l.child, l.own);
        // Achse, Nummer der Bewegung und ob sie ein Winkel ist, vom oberen Glied aus.
        let mut moves: Vec<(usize, usize)> = match j.way {
            Way::Rigid => vec![],
            Way::Turn | Way::Slide => vec![(2, 0)],
            Way::Cylinder => vec![(2, 0), (2, 1)],
            Way::Ball => vec![(2, 0), (1, 1), (0, 2)],
        };
        if l.back {
            moves.reverse();
        }
        let mut head = up.clone();
        let mut place = origin(&at);
        if moves.is_empty() {
            joints += 1;
            _ = writeln!(o, "  <joint name=\"{name}\" type=\"fixed\">{place}<parent link=\"{head}\"/><child link=\"{down}\"/></joint>");
        }
        for (n, (axis, i)) in moves.iter().enumerate() {
            joints += 1;
            let last = n + 1 == moves.len();
            let turn = j.way.free()[*i];
            let unit = |t: bool| if t { std::f64::consts::PI / 180.0 } else { 1e-3 };
            let foot = if last { down.clone() } else { names.take(&format!("{name}_{}_part", n + 1), "part") };
            if !last {
                link(&mut o, &mut names, &foot, &[], &Map::ONE);
            }
            let id = if *i == 0 { name.clone() } else { names.take(&format!("{name}_{}", i + 1), "joint") };
            let r = j.range(*i, vars);
            let kind = match (turn, r) {
                (true, [Some(_), Some(_)]) => "revolute",
                (true, _) => "continuous",
                (false, _) => "prismatic",
            };
            let way: V3 = std::array::from_fn(|k| if k == *axis { if l.back { -1.0 } else { 1.0 } } else { 0.0 });
            _ = write!(o, "  <joint name=\"{id}\" type=\"{kind}\">{place}<parent link=\"{head}\"/><child link=\"{foot}\"/><axis xyz=\"{}\"/>", three(way));
            if kind != "continuous" {
                // Ohne Angabe einen Meter in jede Richtung, denn Schubgelenke brauchen Grenzen.
                let lim = |v: Option<f64>, or: f64| num(v.map_or(or, |v| v * unit(turn)));
                _ = write!(o, "<limit lower=\"{}\" upper=\"{}\" effort=\"100\" velocity=\"{}\"/>", lim(r[0], -1.0), lim(r[1], 1.0), if turn { "3.14" } else { "0.5" });
            }
            if let Some((f, lead)) = j.follow.as_ref().filter(|_| *i == 0).and_then(|f| Some((f, label.get(&f.joint)?))) {
                let first = m.asm.joint(f.joint).is_some_and(|j| j.way.free().first() == Some(&true));
                let k = f.ratio.get(vars).unwrap_or(1.0) * unit(turn) / unit(first);
                _ = write!(o, "<mimic joint=\"{lead}\" multiplier=\"{}\" offset=\"{}\"/>", num(k), num(j.value[0].get(vars).unwrap_or(0.0) * unit(turn)));
            }
            o.push_str("</joint>\n");
            head = foot;
            place = origin(&Map::ONE);
        }
        link(&mut o, &mut names, down, &m.asm.members(l.child), &l.own);
    }
    o.push_str("</robot>\n");
    if files.is_empty() {
        return Err(Error::Empty);
    }
    files.insert(0, (format!("{title}.urdf"), o.into_bytes(), true));
    let files: Vec<_> = files.into_iter().map(|(n, d, z)| (format!("{title}/{n}"), d, z)).collect();
    let data = zip::write(&files).map_err(|e| Error::File(e.message(false)))?;
    Ok(Robot { data, links, joints, loops: tree.loops.len() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asm::{Comp, Joint, Spot, solve};
    use crate::model::Design;
    use serde_json::json;

    fn attr<'a>(s: &'a str, tag: &str, name: &str) -> &'a str {
        let s = &s[s.find(&format!("<{tag}")).unwrap()..];
        let s = &s[s.find(&format!(" {name}=\"")).unwrap() + name.len() + 3..];
        &s[..s.find('"').unwrap()]
    }
    fn vec3(s: &str) -> V3 {
        let v: Vec<f64> = s.split(' ').map(|v| v.parse().unwrap()).collect();
        [v[0], v[1], v[2]]
    }
    fn placed(j: &str) -> Map {
        let r = vec3(attr(j, "origin", "rpy"));
        let mut m = Map::ONE;
        (0..3).for_each(|i| m = m.then(&Map::turn([0.0; 3], std::array::from_fn(|k| f64::from(u8::from(k == i))), r[i])));
        m.then(&Map::shift(mul(vec3(attr(j, "origin", "xyz")), 1000.0)))
    }
    /// Zwei Arme an einem Sockel: Was die Datei beschreibt, steht dort, wo auch die Baugruppe steht.
    #[test]
    fn a_robot_arm_keeps_its_pose() {
        let mut d = Design::new(Model::default());
        for (at, size) in [([0.0, 0.0, 0.0], [40, 40, 20]), ([30.0, 0.0, 20.0], [100, 20, 10]), ([90.0, 10.0, 30.0], [20, 80, 10])] {
            d.add("", serde_json::from_value(json!({"type": "primitive", "shape": "box", "at": at, "size": size, "op": "new"})).unwrap()).unwrap();
        }
        let ids: Vec<BodyId> = d.state().bodies.iter().map(|b| b.id).collect();
        let free = |o: V3, x: V3, y: V3| Spot::Free(Frame { o, x, y });
        d.edit("", |m| {
            let names = ["Sockel", "Arm 1", "Größe"];
            let c: Vec<u32> = names.iter().zip(&ids).map(|(n, b)| { let id = m.id(); m.asm.comps.push(Comp::new(id, (*n).into(), vec![*b])); id }).collect();
            m.asm.comps[0].fixed = true;
            let a = m.id();
            let mut j = Joint::new(a, Way::Turn, c[0], c[1], free([0.0, 0.0, 20.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), free([0.0, 0.0, 20.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]));
            (j.value[0], j.min[0], j.max[0]) = (30.0.into(), Some((-90.0).into()), Some(90.0.into()));
            m.asm.joints.push(j);
            // Von außen nach innen angegeben: Die Achse dreht sich um.
            let b = m.id();
            let mut j = Joint::new(b, Way::Turn, c[2], c[1], free([90.0, 0.0, 30.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]), free([90.0, 0.0, 30.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]));
            (j.value[0], j.gap) = (40.0.into(), 3.0.into());
            m.asm.joints.push(j);
        });
        let (st, vars) = (d.state(), Vars::default());
        let r = urdf(&d.model, &st, &vars, "Mein Roboter", &|_| false, &|b| (format!("k{}", b.0), [200, 100, 50], 8)).unwrap();
        assert_eq!((r.links, r.joints, r.loops), (3, 2, 0));
        let z = zip::Archive::open(&r.data).unwrap();
        let x = String::from_utf8(z.get("Mein_Roboter/Mein_Roboter.urdf").unwrap()).unwrap();
        assert!(x.contains("name=\"Groesse\"") && x.contains("type=\"revolute\"") && x.contains("type=\"continuous\""), "{x}");
        let mass: f64 = attr(&x, "mass", "value").parse().unwrap();
        assert!((mass - 40.0 * 40.0 * 20.0 * 2.7e-6).abs() < 1e-9);
        let ixx: f64 = attr(&x, "inertia", "ixx").parse().unwrap();
        assert!((ixx - mass / 12.0 * (0.04f64.powi(2) + 0.02f64.powi(2))).abs() < 1e-9, "{ixx}");
        // Die Stellung der Baugruppe aus der Datei nachgerechnet.
        let pose = solve(&d.model, &st, &vars, &Default::default(), None);
        let mut at = Map::ONE;
        for (j, (v, c, b)) in x.split("<joint").skip(1).zip([(30.0f64, 1, 1), (40.0, 2, 2)]) {
            let j = format!("<joint{j}");
            at = Map::turn([0.0; 3], vec3(attr(&j, "axis", "xyz")), v.to_radians()).then(&placed(&j)).then(&at);
            let id = d.model.asm.comps[c].id;
            let want = st.bodies[b].solid.moved(&pose.maps[&id]).mass().center;
            let n = attr(&x[x.find(&format!("<link name=\"{}\"", ["", "Arm_1", "Groesse"][c])).unwrap()..], "mesh", "filename").to_string();
            let (s, _) = crate::io::read(&z.get(&format!("Mein_Roboter/{n}")).unwrap(), "stl", 1).unwrap();
            assert!(dist(at.at(s.mass().center), want) < 1e-3, "{c}: {:?} {want:?}", at.at(s.mass().center));
        }
        // Gewählte Kollisionsgeometrie statt des genauen Netzes.
        for (c, want) in [(Crash::Mesh, ""), (Crash::Hull, "_hull.stl"), (Crash::Box, "<box size=\"0.04 0.04 0.02\"/>"), (Crash::Cylinder, "<cylinder"), (Crash::Sphere, "<sphere"), (Crash::None, "")] {
            d.model.look_mut(ids[0]).crash = c;
            let r = urdf(&d.model, &st, &vars, "R", &|_| false, &|b| (format!("k{}", b.0), [200, 100, 50], 8)).unwrap();
            let z = zip::Archive::open(&r.data).unwrap();
            let x = String::from_utf8(z.get("R/R.urdf").unwrap()).unwrap();
            let link = &x[x.find("<link name=\"Sockel\"").unwrap()..];
            let hit = link[..link.find("</link>").unwrap()].split("<collision>").nth(1);
            assert_eq!(hit.is_some(), c != Crash::None, "{link}");
            if c == Crash::Mesh {
                assert!(hit.unwrap().contains("<mesh") && !hit.unwrap().contains("_hull"));
            } else if let Some(h) = hit {
                assert!(h.contains(want), "{h}");
            }
        }
    }
}
