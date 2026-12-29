//! Was ein Modell neben seinen Schritten kennt: Varianten, Auswahlsätze, Ansichten, verknüpfte Dateien, frühere Stände und ihr Vergleich.

use crate::Error;
use crate::asm;
use crate::expr::Num;
use crate::io;
use crate::math::*;
use crate::model::{Blob, Design, Kind, Model, State};
use crate::refs::{BodyId, EdgeRef, FaceRef};
use crate::solid::{Op, Solid, Surf, boolean, unite};
use crate::view::Camera;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

// ---- Varianten ----

/// Zeile der Variantentabelle: Werte für einen Teil der Parameter.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Variant {
    pub name: String,
    pub values: BTreeMap<String, Num>,
}
impl Model {
    /// Setzt die Parameter auf die Werte einer Variante.
    pub fn use_variant(&mut self, i: usize) -> bool {
        let Some(v) = self.variants.get(i).cloned() else { return false };
        self.params.iter_mut().for_each(|p| if let Some(n) = v.values.get(&p.name) { p.expr = n.clone() });
        true
    }
    /// Die Variante, der alle Parameter gerade entsprechen.
    pub fn variant(&self) -> Option<usize> {
        self.variants.iter().position(|v| !v.values.is_empty() && v.values.iter().all(|(n, e)| self.params.iter().any(|p| p.name == *n && p.expr == *e)))
    }
    /// Neue Zeile mit den jetzigen Werten der Spalten, ohne Spalten mit allen Parametern.
    pub fn add_variant(&mut self, name: String) {
        let cols = self.columns();
        let values = self.params.iter().filter(|p| cols.is_empty() || cols.contains(&p.name)).map(|p| (p.name.clone(), p.expr.clone())).collect();
        self.variants.push(Variant { name, values });
    }
    /// Parameter, die in der Tabelle vorkommen, in der Reihenfolge der Parameter.
    pub fn columns(&self) -> Vec<String> {
        self.params.iter().map(|p| p.name.clone()).filter(|n| self.variants.iter().any(|v| v.values.contains_key(n))).collect()
    }
    /// Zieht den Namen eines Parameters in der Tabelle nach.
    pub fn rename_column(&mut self, from: &str, to: &str) {
        for v in &mut self.variants {
            if let Some(n) = v.values.remove(from) {
                v.values.insert(to.into(), n);
            }
        }
    }
    pub fn variants_csv(&self) -> String {
        let cols = self.columns();
        let cell = |s: &str| if s.contains([';', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() };
        let mut o = std::iter::once("Name".to_string()).chain(cols.iter().map(|c| cell(c))).collect::<Vec<_>>().join(";") + "\n";
        for v in &self.variants {
            o += &(std::iter::once(cell(&v.name)).chain(cols.iter().map(|c| v.values.get(c).map_or_else(String::new, |n| cell(&n.0)))).collect::<Vec<_>>().join(";") + "\n");
        }
        o
    }
    /// Liest eine Tabelle; unbekannte Spalten werden zu neuen Parametern. Ersetzt Varianten gleichen Namens.
    pub fn read_variants(&mut self, text: &str) -> Result<usize, Error> {
        let set = pixelflop_core::dataset::rows(text);
        let (Some(cols), true) = (set.first(), set.len() > 1) else { return Err(Error::Damaged) };
        if cols.len() < 2 || !cols[1..].iter().all(|c| crate::expr::valid_name(c.trim())) {
            return Err(Error::Damaged);
        }
        let mut n = 0;
        for row in &set[1..] {
            let name = row.first().map_or("", |s| s.trim());
            let values: BTreeMap<String, Num> = cols[1..].iter().zip(row.iter().skip(1)).filter(|c| !c.1.trim().is_empty()).map(|(c, v)| (c.trim().to_string(), Num(v.trim().replace(',', ".")))).collect();
            if name.is_empty() || values.is_empty() {
                continue;
            }
            for (c, v) in &values {
                if !self.params.iter().any(|p| p.name == *c) {
                    self.params.push(crate::expr::Param { name: c.clone(), expr: v.clone(), note: String::new() });
                }
            }
            let v = Variant { name: name.into(), values };
            match self.variants.iter_mut().find(|x| x.name == v.name) {
                Some(x) => *x = v,
                None => self.variants.push(v),
            }
            n += 1;
        }
        if n == 0 { Err(Error::Damaged) } else { Ok(n) }
    }
}

// ---- Auswahl ----

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Held {
    Body(BodyId),
    Face(FaceRef),
    Edge(EdgeRef),
}
/// Benannte Auswahl, die Änderungen am Modell übersteht.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Set {
    pub name: String,
    pub items: Vec<Held>,
}
/// Kanten mit gleicher Länge, gleichem Radius und gleicher Seite.
pub fn alike(s: &Solid, e: usize) -> Vec<usize> {
    let of = |e: usize| (crate::inspect::edge_size(s, e), s.edges()[e].convex);
    let ((l, r), side) = of(e);
    let near = |a: f64, b: f64| (a - b).abs() < 1e-3 * a.abs().max(b.abs()).max(0.01);
    (0..s.edges().len())
        .filter(|i| !s.edges()[*i].smooth || *i == e)
        .filter(|i| {
            let ((m, q), c) = of(*i);
            c == side && near(l, m) && match (r, q) { (Some(a), Some(b)) => near(a, b), (None, None) => true, _ => false }
        })
        .collect()
}
/// Flächen derselben Art und Größe.
pub fn alike_faces(s: &Solid, f: u32) -> Vec<u32> {
    let near = |a: f64, b: f64| (a - b).abs() < 1e-3 * a.abs().max(b.abs()).max(0.01);
    let a = s.face_area(f);
    let same = |x: &Surf, y: &Surf| match (x, y) {
        (Surf::Plane { .. }, Surf::Plane { .. }) | (Surf::Free, Surf::Free) => true,
        (Surf::Cylinder { r, .. }, Surf::Cylinder { r: q, .. }) | (Surf::Sphere { r, .. }, Surf::Sphere { r: q, .. }) => near(*r, *q),
        (Surf::Cone { k, .. }, Surf::Cone { k: l, .. }) => near(*k, *l),
        (Surf::Torus { big, small, .. }, Surf::Torus { big: b, small: c, .. }) => near(*big, *b) && near(*small, *c),
        _ => false,
    };
    (0..s.faces.len() as u32).filter(|i| *i == f || same(&s.faces[f as usize].surf, &s.faces[*i as usize].surf) && near(a, s.face_area(*i))).collect()
}
/// Kantenzug: alle Kanten, die ohne Knick aneinander anschließen.
pub fn chain(s: &Solid, e: usize) -> Vec<usize> {
    let edges = s.edges();
    let end = |i: usize, last: bool| {
        let p = &edges[i].pts;
        let (a, b) = if last { (p[p.len() - 1], p[p.len() - 2]) } else { (p[0], p[1]) };
        (a, unit(sub(s.verts[a as usize], s.verts[b as usize])))
    };
    let mut out = vec![e];
    let mut open = vec![e];
    while let Some(i) = open.pop() {
        if edges[i].closed {
            continue;
        }
        for (v, d) in [end(i, false), end(i, true)] {
            let next = (0..edges.len()).filter(|j| !out.contains(j) && !edges[*j].closed && !edges[*j].smooth).flat_map(|j| [end(j, false), end(j, true)].map(|x| (j, x))).filter(|(_, (w, _))| *w == v).map(|(j, (_, q))| (j, -dot(d, q))).max_by(|a, b| a.1.total_cmp(&b.1));
            // Bögen bestehen aus kurzen Sehnen, deshalb zählt bis etwa 15 Grad als glatt.
            if let Some((j, _)) = next.filter(|n| n.1 > 0.966) {
                out.push(j);
                open.push(j);
            }
        }
    }
    out.sort_unstable();
    out
}

// ---- Ansichten ----

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    pub cam: Camera,
    /// Schnitt: Achse, Lage, Seite.
    #[serde(default)]
    pub section: Option<(usize, f64, bool)>,
    /// Explosionsansicht, 0 bis 1.
    #[serde(default)]
    pub apart: f64,
    #[serde(default)]
    pub hidden: Vec<BodyId>,
    #[serde(default)]
    pub off: Vec<u32>,
    /// Objektiv, wenn die Ansicht als Kamera zum Rendern gemerkt wurde.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<crate::light::Lens>,
}

// ---- Verknüpfte Dateien ----

/// Körper aus einer anderen Datei.
pub struct Linked {
    pub name: String,
    pub solid: Solid,
    pub color: Option<[u8; 3]>,
    pub material: usize,
}
/// Kennzahl eines Inhalts, um Änderungen zu bemerken.
pub fn stamp(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}
/// Sichtbare Körper einer Datei in ihrer jetzigen Lage.
pub fn read_linked(data: &[u8], ext: &str) -> Result<Vec<Linked>, Error> {
    if pixelflop_core::io::current(ext) != io::EXT {
        let mut m = Model::default();
        io::import(&mut m, data, ext)?;
        let d = Design::new(m);
        return Ok(d.state().bodies.iter().map(|b| { let l = d.model.look(b.id); Linked { name: l.map_or_else(String::new, |l| l.name.clone()), solid: (*b.solid).clone(), color: l.and_then(|l| l.color), material: 0 } }).collect());
    }
    let d = Design::new(io::load(data)?);
    let st = d.state();
    let pose = asm::solve(&d.model, &st, &d.vars, &Default::default(), None);
    let st = asm::Stage::default().place(&d.model, &st, &pose.maps);
    let off = |b: BodyId| d.model.look(d.model.asm.source(b)).is_some_and(|l| l.hidden) || d.model.asm.owner(b).and_then(|c| d.model.asm.comp(c)).is_some_and(|c| c.hidden);
    let v: Vec<Linked> = st.bodies.iter().filter(|b| !off(b.id)).map(|b| { let l = d.model.look(b.id).or(d.model.look(d.model.asm.source(b.id))); Linked { name: l.map_or_else(String::new, |l| l.name.clone()), solid: (*b.solid).clone(), color: l.and_then(|l| l.color), material: l.map_or(0, |l| l.material) } }).collect();
    if v.is_empty() { Err(Error::Empty) } else { Ok(v) }
}
/// Namen der Flächen gelten nur in ihrer Datei; hier bekommen sie die Nummer des Schritts und bleiben bei Änderungen gleich.
fn own(s: &mut Solid, step: u32) {
    for f in &mut s.faces {
        let n = f.name;
        f.name.part = (stamp(&[n.feat.to_le_bytes(), n.part.to_le_bytes(), n.copy.to_le_bytes()].concat()) >> 32) as u32;
        (f.name.feat, f.name.copy) = (step, 0);
    }
}
impl Model {
    /// Legt eine Datei als Schritt an, der mit ihr verbunden bleibt.
    pub fn link(&mut self, file: String, data: &[u8], ext: &str) -> Result<u32, Error> {
        let list = read_linked(data, ext)?;
        let id = self.push(Kind::Link { file, stamp: 0, blobs: vec![] });
        for (i, l) in list.iter().enumerate() {
            let k = self.look_mut(BodyId(id, i as u32));
            (k.name, k.color, k.material) = (l.name.clone(), l.color, l.material);
        }
        self.fill_link(id, list, stamp(data));
        Ok(id)
    }
    /// Übernimmt den neuen Inhalt einer verknüpften Datei. `false`, wenn sich nichts geändert hat.
    pub fn relink(&mut self, id: u32, data: &[u8], ext: &str) -> Result<bool, Error> {
        let new = stamp(data);
        if !matches!(self.step(id).map(|s| &s.kind), Some(Kind::Link { stamp, .. }) if *stamp != new) {
            return Ok(false);
        }
        let list = read_linked(data, ext)?;
        self.fill_link(id, list, new);
        Ok(true)
    }
    fn fill_link(&mut self, id: u32, list: Vec<Linked>, new: u64) {
        let ids: Vec<u32> = list
            .into_iter()
            .map(|mut l| {
                own(&mut l.solid, id);
                let b = self.id();
                self.blobs.insert(b, Blob::Mesh(Arc::new(l.solid)));
                b
            })
            .collect();
        if let Some(Kind::Link { stamp, blobs, .. }) = self.step_mut(id).map(|s| &mut s.kind) {
            (*stamp, *blobs) = (new, ids);
        }
    }
}

// ---- Frühere Stände ----

/// Gesicherter Stand in der Datei.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Version {
    /// Sekunden seit 1970.
    pub time: u64,
    #[serde(default)]
    pub note: String,
    pub model: Model,
}
/// So viele Stände bleiben in der Datei; die ältesten fallen heraus, benannte bleiben.
pub const KEEP: usize = 30;
pub fn remember(list: &mut Vec<Version>, m: &Model, time: u64, note: String) {
    if note.is_empty() && list.last().is_some_and(|v| v.model == *m) {
        return;
    }
    list.push(Version { time, note, model: m.clone() });
    while list.len() > KEEP {
        let i = list.iter().position(|v| v.note.is_empty()).unwrap_or(0);
        list.remove(i);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Both,
    /// Nur im alten Stand.
    Gone,
    /// Nur im neuen Stand.
    New,
}
/// Vergleicht zwei Stände Körper für Körper; `mixed`, wenn die Nummern nichts miteinander zu tun haben.
pub fn compare(old: &State, new: &State, mixed: bool) -> Vec<(Side, Arc<Solid>)> {
    let mut out = vec![];
    let mut pair = |a: Option<&Arc<Solid>>, b: Option<&Arc<Solid>>| match (a, b) {
        (Some(a), Some(b)) => {
            let (p, q) = (a.mass(), b.mass());
            let same = Arc::ptr_eq(a, b) || a.tris.len() == b.tris.len() && (p.volume - q.volume).abs() < 1e-6 * p.volume.max(1.0) && dist(p.center, q.center) < 1e-6 && (p.area - q.area).abs() < 1e-6 * p.area.max(1.0);
            if same {
                out.push((Side::Both, b.clone()));
                return;
            }
            for (side, r) in [(Side::Both, boolean(a, b, Op::Intersect)), (Side::Gone, boolean(a, b, Op::Cut)), (Side::New, boolean(b, a, Op::Cut))] {
                match r {
                    Ok(s) if s.mass().volume > 1e-6 => out.push((side, Arc::new(s))),
                    Ok(_) => {}
                    // Lässt sich nichts verrechnen, zeigen beide Stände wenigstens ihre ganze Form.
                    Err(_) if side != Side::Both => out.push((side, if side == Side::Gone { a.clone() } else { b.clone() })),
                    Err(_) => {}
                }
            }
        }
        (Some(a), None) => out.push((Side::Gone, a.clone())),
        (None, Some(b)) => out.push((Side::New, b.clone())),
        _ => {}
    };
    if mixed {
        let all = |s: &State| unite(&s.bodies.iter().map(|b| b.solid.clone()).collect::<Vec<_>>()).ok().filter(|s| !s.is_empty()).map(Arc::new);
        pair(all(old).as_ref(), all(new).as_ref());
        return out;
    }
    for a in &old.bodies {
        pair(Some(&a.solid), new.body(a.id).ok().map(|b| &b.solid));
    }
    for b in new.bodies.iter().filter(|b| old.body(b.id).is_err()) {
        pair(None, Some(&b.solid));
    }
    out
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Added,
    Removed,
    Changed,
}
/// Schritte und Parameter, die sich unterscheiden: im neuen Stand vorhandene mit ihrer dortigen Nummer.
pub fn changes(old: &Model, new: &Model) -> (Vec<(What, u32)>, Vec<(What, String)>) {
    let mut s = vec![];
    for x in &new.steps {
        match old.step(x.id) {
            None => s.push((What::Added, x.id)),
            Some(y) if y.kind != x.kind || y.off != x.off => s.push((What::Changed, x.id)),
            _ => {}
        }
    }
    s.extend(old.steps.iter().filter(|x| new.step(x.id).is_none()).map(|x| (What::Removed, x.id)));
    let mut p = vec![];
    for x in &new.params {
        match old.params.iter().find(|y| y.name == x.name) {
            None => p.push((What::Added, x.name.clone())),
            Some(y) if y.expr != x.expr => p.push((What::Changed, x.name.clone())),
            _ => {}
        }
    }
    p.extend(old.params.iter().filter(|x| !new.params.iter().any(|y| y.name == x.name)).map(|x| (What::Removed, x.name.clone())));
    (s, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::Prim;
    use crate::refs::PlaneRef;

    fn bar(size: [&str; 3]) -> Kind {
        Kind::Primitive { shape: Prim::Box, on: PlaneRef::Xy, at: [0.0; 3].map(Into::into), size: size.map(Into::into), turn: 0.0.into(), op: Default::default(), targets: vec![] }
    }
    #[test]
    fn variants_switch_and_travel_as_a_table() {
        let mut m = Model::default();
        m.params.push(crate::expr::Param { name: "b".into(), expr: 10.0.into(), note: String::new() });
        let mut d = Design::new(m);
        d.add("", bar(["b", "10", "10"])).unwrap();
        d.edit("", |m| m.add_variant("klein".into()));
        assert_eq!(d.model.read_variants("Name;b;h\ngroß;30;5\nklein;12;4\n").unwrap(), 2);
        assert_eq!(d.model.columns(), ["b", "h"]);
        assert!(d.model.params.len() == 2 && d.model.variant().is_none());
        d.edit("", |m| m.use_variant(1));
        assert!(d.model.variant() == Some(1) && (d.state().bodies[0].solid.mass().volume - 3000.0).abs() < 1e-6);
        assert_eq!(d.model.variants_csv(), "Name;b;h\nklein;12;4\ngroß;30;5\n");
        assert!(d.rename_param("", 0, "breite"));
        assert_eq!(d.model.columns(), ["breite", "h"]);
        assert!(d.model.read_variants("Unsinn").is_err());
    }
    #[test]
    fn edges_that_belong_together() {
        let mut d = Design::default();
        let id = d.add("", bar(["40", "20", "10"])).unwrap();
        let s = d.state().bodies[0].solid.clone();
        let up: Vec<usize> = (0..12).filter(|e| s.edge_pts(&s.edges()[*e]).windows(2).all(|w| (w[0][2] - w[1][2]).abs() > 1.0)).collect();
        assert_eq!(alike(&s, up[0]).len(), 4);
        assert_eq!(chain(&s, up[0]), [up[0]]);
        assert_eq!(alike_faces(&s, 0).len(), 2);
        let edges = up.iter().map(|e| EdgeRef::to(BodyId(id, 0), &s, &s.edges()[*e])).collect();
        d.add("", Kind::Fillet { edges, r: 4.0.into(), r2: None }).unwrap();
        let s = d.state().bodies[0].solid.clone();
        let top = (0..s.edges().len()).find(|e| !s.edges()[*e].smooth && s.edge_pts(&s.edges()[*e]).iter().all(|p| p[2] > 9.99)).unwrap();
        // Vier Geraden und vier Bögen oben herum.
        assert_eq!(chain(&s, top).len(), 8);
    }
    #[test]
    fn linked_files_follow_their_source() {
        let mut d = Design::default();
        let k = d.add("", bar(["10", "10", "10"])).unwrap();
        d.model.look_mut(BodyId(k, 0)).name = "Klotz".into();
        let a = io::save(&d.model, None).unwrap();
        d.replace("", k, bar(["20", "10", "10"])).unwrap();
        let b = io::save(&d.model, None).unwrap();
        let mut host = Design::default();
        let id = host.edit("", |m| m.link("klotz.pf3d".into(), &a, io::EXT)).unwrap();
        let of = |d: &Design| d.state().bodies.iter().map(|b| b.solid.mass().volume).sum::<f64>().round();
        assert_eq!((of(&host), host.model.look(BodyId(id, 0)).unwrap().name.as_str()), (1000.0, "Klotz"));
        let names: Vec<_> = host.state().bodies[0].solid.faces.iter().map(|f| f.name).collect();
        assert!(!host.edit("", |m| m.relink(id, &a, io::EXT)).unwrap());
        assert!(host.edit("", |m| m.relink(id, &b, io::EXT)).unwrap());
        assert_eq!(of(&host), 2000.0);
        assert!(host.state().bodies[0].solid.faces.iter().all(|f| names.contains(&f.name)));
        // Der Inhalt liegt mit in der Datei, auch wenn die Quelle fehlt.
        let back = Design::new(io::load(&io::save(&host.model, None).unwrap()).unwrap());
        assert_eq!(of(&back), 2000.0);
    }
    #[test]
    fn versions_are_kept_and_compared() {
        let mut d = Design::default();
        let k = d.add("", bar(["10", "10", "10"])).unwrap();
        let mut list = vec![];
        remember(&mut list, &d.model, 1, String::new());
        remember(&mut list, &d.model, 2, String::new());
        assert_eq!(list.len(), 1);
        let old = Design::new(list[0].model.clone());
        d.replace("", k, bar(["14", "8", "10"])).unwrap();
        d.add("", bar(["4", "4", "20"])).unwrap();
        for i in 0..40 {
            remember(&mut list, &d.model, i, if i == 0 { "Muster".into() } else { format!("{}", i % 2) }.replace(['0', '1'], ""));
            d.edit("", |m| m.params.push(crate::expr::Param { name: format!("p{i}"), expr: 1.0.into(), note: String::new() }));
        }
        assert!(list.len() == KEEP && list[0].note == "Muster");
        let c = compare(&old.state(), &d.state(), false);
        let sum = |s: Side| c.iter().filter(|x| x.0 == s).map(|x| x.1.mass().volume).sum::<f64>().round();
        assert_eq!((sum(Side::Both), sum(Side::Gone), sum(Side::New)), (800.0, 200.0, 320.0 + 320.0));
        let (s, p) = changes(&old.model, &d.model);
        assert!(s.len() == 2 && s[0] == (What::Changed, k) && p.len() == 40);
        let data = io::save_all(&d.model, None, &list).unwrap();
        let (m, back) = io::load_all(&data).unwrap();
        assert!(m.steps == d.model.steps && back.len() == KEEP && back[0].note == "Muster");
    }
}
