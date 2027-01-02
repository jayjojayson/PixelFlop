//! Die Zeitleiste als Ganzes: Ordner, mehrere Schritte zugleich verschieben, kopieren und löschen, Zusammenhänge zwischen Schritten.

use crate::expr::Param;
use crate::model::{Blob, Design, Kind, Look, Model, State, Step};
use crate::refs::BodyId;
use crate::skin::{Grain, Skin};
use crate::ties;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// Ordner der Zeitleiste. Seine Schritte liegen immer am Stück.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    /// Zugeklappt.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shut: bool,
}

/// Warum sich Schritte nicht verschieben lassen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stuck {
    /// Der erste braucht den zweiten vor sich.
    Needs(u32, u32),
    /// Dieser Schritt würde danach scheitern.
    Fails(u32),
}

/// Womit Schritte zusammenhängen, auch über mehrere Ecken.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kin {
    /// Darauf bauen sie auf.
    pub bases: BTreeSet<u32>,
    /// Das baut auf ihnen auf.
    pub heirs: BTreeSet<u32>,
}

/// Kopierte Schritte mit allem, was sie in einem anderen Modell brauchen.
#[derive(Clone, Debug, Default)]
pub struct Bundle {
    /// Die gewählten Schritte und davor ihre Grundlagen.
    steps: Vec<Step>,
    chosen: Vec<u32>,
    looks: Vec<Look>,
    params: Vec<Param>,
    blobs: BTreeMap<u32, Blob>,
}
impl Bundle {
    pub fn len(&self) -> usize {
        self.chosen.len()
    }
    pub fn is_empty(&self) -> bool {
        self.chosen.is_empty()
    }
    /// Sind alle Grundlagen in diesem Modell noch da?
    pub fn fits(&self, m: &Model) -> bool {
        self.steps.iter().all(|s| self.chosen.contains(&s.id) || m.step(s.id).is_some())
    }
}

impl Model {
    pub fn group(&self, id: u32) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }
    /// Schritte eines Ordners.
    pub fn inside(&self, group: u32) -> Vec<u32> {
        self.steps.iter().filter(|s| s.group == Some(group)).map(|s| s.id).collect()
    }
    /// Bringt die Ordner in Ordnung: Jeder liegt am Stück, leere verschwinden.
    pub fn tidy(&mut self) {
        if self.groups.is_empty() && self.steps.iter().all(|s| s.group.is_none()) {
            return;
        }
        let mut best: HashMap<u32, (usize, usize)> = HashMap::new();
        let mut i = 0;
        while i < self.steps.len() {
            let g = self.steps[i].group;
            let n = self.steps[i..].iter().take_while(|s| s.group == g).count();
            if let Some(g) = g.filter(|g| self.groups.iter().any(|x| x.id == *g)) {
                let b = best.entry(g).or_default();
                if n > b.1 {
                    *b = (i, n);
                }
            }
            i += n;
        }
        for (i, s) in self.steps.iter_mut().enumerate() {
            s.group = s.group.filter(|g| best.get(g).is_some_and(|(a, n)| (*a..a + n).contains(&i)));
        }
        self.groups.retain(|g| best.contains_key(&g.id));
    }
    /// Nimmt Schritte heraus; die Zeitmarke bleibt an ihrer Stelle.
    pub fn take_out(&mut self, ids: &[u32]) {
        if let Some(u) = self.upto {
            self.upto = Some(self.steps.iter().take(u).filter(|s| !ids.contains(&s.id)).count());
        }
        self.steps.retain(|s| !ids.contains(&s.id));
        self.upto = self.upto.filter(|u| *u < self.steps.len());
    }
    /// Legt Schritte an die Lücke `to` (0 ist ganz vorn) und in einen Ordner. Die Marke bleibt zwischen ihren Nachbarn.
    fn lay(&mut self, ids: &[u32], to: usize, group: Option<Option<u32>>) {
        let at = self.steps.iter().take(to).filter(|s| !ids.contains(&s.id)).count();
        let mark = self.upto.map(|u| self.steps.iter().take(u).filter(|s| !ids.contains(&s.id)).count());
        let (mut moved, mut rest): (Vec<Step>, Vec<Step>) = std::mem::take(&mut self.steps).into_iter().partition(|s| ids.contains(&s.id));
        if let Some(g) = group {
            moved.iter_mut().for_each(|s| s.group = g);
        }
        let n = moved.len();
        rest.splice(at..at, moved);
        self.steps = rest;
        self.upto = mark.map(|m| if at <= m { m + n } else { m }).filter(|u| *u < self.steps.len());
        self.tidy();
    }
}

/// Flächen, die von diesen Schritten stammen.
pub fn faces_of(st: &State, steps: &[u32]) -> Vec<(BodyId, Vec<u32>)> {
    st.bodies.iter().map(|b| (b.id, b.solid.faces.iter().enumerate().filter(|(_, f)| steps.contains(&f.name.feat)).map(|(i, _)| i as u32).collect::<Vec<_>>())).filter(|x| !x.1.is_empty()).collect()
}
/// Aus einer Rundung wird eine Fase und umgekehrt.
pub fn turned(k: &Kind) -> Option<Kind> {
    match k {
        Kind::Fillet { edges, r, .. } => Some(Kind::Chamfer { edges: edges.clone(), a: r.clone(), b: None }),
        Kind::Chamfer { edges, a, .. } => Some(Kind::Fillet { edges: edges.clone(), r: a.clone(), r2: None }),
        _ => None,
    }
}

impl Design {
    /// Körper, die dieser Schritt erzeugt oder verändert hat.
    pub fn changed(&self, step: u32) -> Vec<BodyId> {
        let Some(i) = self.model.steps.iter().position(|s| s.id == step) else { return vec![] };
        let (a, b) = (self.before(step), self.after(i));
        b.bodies.iter().filter(|x| a.body(x.id).ok().is_none_or(|o| !Arc::ptr_eq(&o.solid, &x.solid))).map(|x| x.id).collect()
    }
    /// Worauf ein Schritt unmittelbar beruht: seine Bezüge und die Schritte, deren Körper er verändert.
    pub fn needs(&self, id: u32) -> Vec<u32> {
        let mut v = self.model.step(id).map_or_else(Vec::new, |s| ties::roots(&s.kind));
        v.extend(self.changed(id).iter().map(|b| b.0));
        v.retain(|i| *i != id && self.model.step(*i).is_some());
        v.sort_unstable();
        v.dedup();
        v
    }
    /// Worauf Schritte beruhen und was auf ihnen beruht.
    pub fn kin(&self, ids: &[u32]) -> Kin {
        let net: Vec<(u32, Vec<u32>)> = self.model.steps.iter().map(|s| (s.id, self.needs(s.id))).collect();
        let walk = |next: &dyn Fn(u32) -> Vec<u32>| {
            let (mut seen, mut open) = (BTreeSet::new(), ids.to_vec());
            while let Some(i) = open.pop() {
                for n in next(i) {
                    if !ids.contains(&n) && self.model.step(n).is_some() && seen.insert(n) {
                        open.push(n);
                    }
                }
            }
            seen
        };
        Kin {
            bases: walk(&|i| net.iter().find(|n| n.0 == i).map(|n| n.1.clone()).unwrap_or_default()),
            heirs: walk(&|i| net.iter().filter(|n| n.0 != i && n.1.contains(&i)).map(|n| n.0).collect()),
        }
    }
    /// Bauteile, an denen jeder Schritt arbeitet, das wichtigste zuerst. Skizzen und Ebenen zählen zu dem Schritt, der sie braucht.
    pub fn homes(&self) -> Vec<Vec<u32>> {
        let steps = &self.model.steps;
        let asm = &self.model.asm;
        if asm.comps.is_empty() {
            return vec![vec![]; steps.len()];
        }
        let mut v: Vec<Vec<u32>> = steps
            .iter()
            .map(|s| {
                let mut c: Vec<u32> = vec![];
                for o in self.changed(s.id).into_iter().filter_map(|b| asm.owner(b)) {
                    if !c.contains(&o) {
                        c.push(o);
                    }
                }
                c
            })
            .collect();
        for i in (0..steps.len()).rev() {
            if v[i].is_empty() {
                let user = (i + 1..steps.len()).find(|j| !v[*j].is_empty() && ties::uses(&steps[*j].kind).contains(&steps[i].id));
                v[i] = user.map(|j| v[j][..1].to_vec()).unwrap_or_default();
            }
        }
        v
    }

    /// Verschiebt Schritte an die Lücke `to`, auf Wunsch in einen Ordner oder heraus. Gibt an, ob sich etwas geändert hat.
    /// Kein Schritt kommt vor einen, den er braucht, und keiner darf danach scheitern.
    pub fn shift(&mut self, label: &str, ids: &[u32], to: usize, group: Option<Option<u32>>) -> Result<bool, Stuck> {
        let old = self.model.clone();
        let mut new = old.clone();
        new.lay(ids, to, group);
        if new == old {
            return Ok(false);
        }
        let spot = |m: &Model| -> HashMap<u32, usize> { m.steps.iter().enumerate().map(|(i, s)| (s.id, i)).collect() };
        let (a, b) = (spot(&old), spot(&new));
        for s in &new.steps {
            for u in ties::uses(&s.kind) {
                if a.get(&u).is_some_and(|u| *u < a[&s.id]) && b[&u] > b[&s.id] {
                    return Err(Stuck::Needs(s.id, u));
                }
            }
        }
        let bad: Vec<u32> = old.steps.iter().filter(|s| self.error(s.id).is_some()).map(|s| s.id).collect();
        let net: HashMap<u32, Vec<u32>> = old.steps.iter().map(|s| (s.id, self.needs(s.id))).collect();
        self.model = new;
        self.update();
        let fail = self.model.steps.iter().find(|s| self.error(s.id).is_some() && !bad.contains(&s.id)).map(|s| s.id);
        if let Some(f) = fail {
            self.model = old;
            self.update();
            return Err(net[&f].iter().find(|u| a[u] < a[&f] && b[u] > b[&f]).map_or(Stuck::Fails(f), |u| Stuck::Needs(f, *u)));
        }
        self.record(label, old);
        Ok(true)
    }
    /// Verschiebt einen Schritt an diese Stelle; nie vor einen, den er braucht. Zwischen zwei Schritten eines Ordners gehört er dazu.
    pub fn reorder(&mut self, label: &str, id: u32, to: usize) -> bool {
        let steps = &self.model.steps;
        let Some(from) = steps.iter().position(|s| s.id == id) else { return false };
        let rest: Vec<&Step> = steps.iter().filter(|s| s.id != id).collect();
        let to = to.min(rest.len());
        let own = steps[from].group;
        let (a, b) = (to.checked_sub(1).and_then(|i| rest[i].group), rest.get(to).and_then(|s| s.group));
        let group = if own.is_some() && (a == own || b == own) { own } else { a.filter(|_| a == b) };
        self.shift(label, &[id], if to > from { to + 1 } else { to }, Some(group)).unwrap_or(false)
    }

    /// Legt Schritte in einen neuen Ordner. Liegen sie verstreut, rücken sie zusammen; geht das nicht, kommt alles dazwischen mit hinein.
    pub fn bundle(&mut self, label: &str, ids: &[u32], name: &str) -> Option<u32> {
        let old = self.model.clone();
        let at: Vec<usize> = old.steps.iter().enumerate().filter(|(_, s)| ids.contains(&s.id)).map(|(i, _)| i).collect();
        let (first, last) = (*at.first()?, *at.last()?);
        let mut ids: Vec<u32> = at.iter().map(|i| old.steps[*i].id).collect();
        let undo = self.undo_depth();
        if last - first + 1 > ids.len() && self.shift(label, &ids, first, None).is_err() && self.shift(label, &ids, last + 1, None).is_err() {
            ids = old.steps[first..=last].iter().map(|s| s.id).collect();
        }
        self.forget(undo);
        let id = self.model.id();
        self.model.groups.push(Group { id, name: name.into(), shut: false });
        self.model.steps.iter_mut().filter(|s| ids.contains(&s.id)).for_each(|s| s.group = Some(id));
        self.record(label, old);
        self.update();
        Some(id)
    }
    /// Löst einen Ordner auf; seine Schritte bleiben.
    pub fn unbundle(&mut self, label: &str, group: u32) {
        self.edit(label, |m| m.steps.iter_mut().filter(|s| s.group == Some(group)).for_each(|s| s.group = None));
    }

    /// Schritte, die ohne diese scheitern würden, auch einer nach dem anderen.
    pub fn doomed(&self, ids: &[u32]) -> Vec<u32> {
        let mut gone = ids.to_vec();
        let mut d = self.probe();
        loop {
            // Was nicht gerechnet wird, lässt sich nur an den Bezügen erkennen.
            let end = d.model.upto.unwrap_or(usize::MAX);
            let idle: Vec<u32> = d.model.steps.iter().enumerate().filter(|(i, s)| (*i >= end || s.off) && !gone.contains(&s.id) && ties::uses(&s.kind).iter().any(|u| gone.contains(u))).map(|(_, s)| s.id).collect();
            d.model.take_out(&gone);
            d.update();
            let mut more: Vec<u32> = d.model.steps.iter().filter(|s| d.error(s.id).is_some() && self.error(s.id).is_none()).map(|s| s.id).collect();
            more.extend(idle);
            if more.is_empty() {
                break;
            }
            gone.extend(more);
        }
        self.model.steps.iter().map(|s| s.id).filter(|i| gone.contains(i) && !ids.contains(i)).collect()
    }

    /// Kopiert Schritte samt dem, was sie in einem anderen Modell brauchen.
    pub fn pick_up(&self, ids: &[u32]) -> Bundle {
        let m = &self.model;
        let bases = self.kin(ids).bases;
        let steps: Vec<Step> = m.steps.iter().filter(|s| ids.contains(&s.id) || bases.contains(&s.id)).cloned().collect();
        let chosen: Vec<u32> = steps.iter().map(|s| s.id).filter(|i| ids.contains(i)).collect();
        let looks: Vec<Look> = m.looks.iter().filter(|l| steps.iter().any(|s| s.id == l.body.0)).cloned().collect();
        // Parameter, die in einer Formel vorkommen, auch über andere Parameter.
        let words = |s: &str| -> BTreeSet<String> { s.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty()).map(String::from).collect() };
        let mut known = words(&serde_json::to_string(&steps).unwrap_or_default());
        while let Some(p) = m.params.iter().find(|p| known.contains(&p.name) && !words(&p.expr.0).is_subset(&known)) {
            known.extend(words(&p.expr.0));
        }
        let params = m.params.iter().filter(|p| known.contains(&p.name)).cloned().collect();
        let part = Model { steps, looks, ..Model::default() };
        let blobs = part.used_blobs().into_iter().filter_map(|b| Some((b, m.blobs.get(&b)?.clone()))).collect();
        Bundle { steps: part.steps, chosen, looks: part.looks, params, blobs }
    }
    /// Fügt kopierte Schritte an der Zeitmarke ein und gibt die neuen zurück. `home` ist das Modell, aus dem sie stammen:
    /// Dort bleiben Bezüge auf alles, was nicht mitkopiert ist, erhalten. Anderswo kommen die Grundlagen mit.
    pub fn put_down(&mut self, label: &str, b: &Bundle, home: bool) -> Vec<u32> {
        let steps: Vec<Step> = b.steps.iter().filter(|s| !home || b.chosen.contains(&s.id)).cloned().collect();
        self.edit(label, |m| {
            let mut swap: HashMap<u32, u32> = HashMap::new();
            if !home {
                for p in &b.params {
                    if !m.params.iter().any(|x| x.name == p.name) {
                        m.params.push(p.clone());
                    }
                }
                for (i, blob) in &b.blobs {
                    let n = m.id();
                    m.blobs.insert(n, blob.clone());
                    swap.insert(*i, n);
                }
            }
            let blob = |i: &mut u32| *i = swap.get(i).copied().unwrap_or(*i);
            let new: HashMap<u32, u32> = steps.iter().map(|s| (s.id, m.id())).collect();
            let at = m.upto.unwrap_or(m.steps.len()).min(m.steps.len());
            let group = at.checked_sub(1).and_then(|i| m.steps[i].group).filter(|g| m.steps.get(at).is_some_and(|s| s.group == Some(*g)));
            let mut made = vec![];
            for mut s in steps {
                s.id = new[&s.id];
                s.group = group;
                ties::visit(&mut s.kind, &mut |i, _| *i = new.get(i).copied().unwrap_or(if home { *i } else { 0 }));
                match &mut s.kind {
                    Kind::Mesh { blob: i } | Kind::Cloud { blob: i, .. } | Kind::Relief { blob: i, .. } | Kind::Canvas { blob: i, .. } => blob(i),
                    Kind::Link { blobs, .. } => blobs.iter_mut().for_each(&blob),
                    _ => {}
                }
                made.push(s.id);
                m.steps.insert(at + made.len() - 1, s);
            }
            m.upto = m.upto.map(|u| u + made.len());
            for l in &b.looks {
                if let Some(n) = new.get(&l.body.0) {
                    let mut l = Look { body: BodyId(*n, l.body.1), ..l.clone() };
                    if let Some(Skin { grain: Grain::Image(i), .. }) = &mut l.skin {
                        blob(i);
                    }
                    m.looks.push(l);
                }
            }
            made
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn step(d: &mut Design, v: serde_json::Value) -> u32 {
        d.add("", serde_json::from_value(v).unwrap()).unwrap()
    }
    fn boxed(d: &mut Design, x: f64) -> u32 {
        step(d, json!({"type": "primitive", "shape": "box", "at": [x, 0, 0], "size": [10, 10, 10], "op": "new"}))
    }
    /// Rundet eine senkrechte Kante des Quaders.
    fn fillet(d: &mut Design, b: u32) -> u32 {
        let at = {
            let st = d.state();
            let s = &st.body(BodyId(b, 0)).unwrap().solid;
            let e = s.edges().iter().find(|e| { let p = s.edge_pts(e); (p[0][2] - p[1][2]).abs() > 1.0 }).unwrap();
            crate::refs::EdgeRef::to(BodyId(b, 0), s, e)
        };
        step(d, json!({"type": "fillet", "edges": [at], "r": "1"}))
    }
    fn order(d: &Design) -> Vec<u32> {
        d.model.steps.iter().map(|s| s.id).collect()
    }
    fn volume(d: &Design) -> f64 {
        d.state().bodies.iter().map(|b| b.solid.mass().volume).sum()
    }

    #[test]
    fn steps_move_together_and_keep_their_order() {
        let mut d = Design::default();
        let (a, b) = (boxed(&mut d, 0.0), boxed(&mut d, 30.0));
        let f = fillet(&mut d, a);
        let c = boxed(&mut d, 60.0);
        let v = volume(&d);
        // Der Quader zieht seine Rundung mit.
        assert_eq!(d.shift("", &[a, f], 4, None), Ok(true));
        assert_eq!(order(&d), [b, c, a, f]);
        assert!((volume(&d) - v).abs() < 1e-6);
        assert_eq!(d.shift("", &[f], 0, None), Err(Stuck::Needs(f, a)));
        assert_eq!(d.shift("", &[a], 4, None), Err(Stuck::Needs(f, a)));
        assert_eq!(d.shift("", &[c], 1, None), Ok(false));
        // Die Marke bleibt zwischen ihren Nachbarn.
        d.edit("", |m| m.upto = Some(2));
        assert_eq!(d.shift("", &[b], 4, None), Ok(true));
        assert_eq!((order(&d), d.model.upto), (vec![c, a, f, b], Some(1)));
        assert!(d.undo() && order(&d) == [b, c, a, f] && d.model.upto == Some(2));
        assert!(d.reorder("", c, 3) && order(&d) == [b, a, f, c]);
        assert!(!d.reorder("", f, 0));
    }
    #[test]
    fn folders_stay_in_one_piece() {
        let mut d = Design::default();
        let l: Vec<u32> = (0..6).map(|i| boxed(&mut d, i as f64 * 20.0)).collect();
        let n = d.changes();
        let g = d.bundle("", &[l[1], l[3]], "Bohrungen").unwrap();
        // Verstreute Schritte rücken zusammen, und das zählt als eine Änderung.
        assert_eq!((order(&d), d.model.inside(g), d.changes()), (vec![l[0], l[1], l[3], l[2], l[4], l[5]], vec![l[1], l[3]], n + 1));
        // Mitten hinein gehört ein Schritt dazu, am Rand nicht.
        assert!(d.reorder("", l[5], 2));
        assert_eq!(d.model.inside(g), [l[1], l[5], l[3]]);
        assert!(d.reorder("", l[4], 1) && d.model.step(l[4]).unwrap().group.is_none());
        d.edit("", |m| m.upto = Some(3));
        let new = boxed(&mut d, 200.0);
        assert_eq!(d.model.inside(g), [l[1], new, l[5], l[3]]);
        // Ein neuer Ordner aus der Mitte lässt vom alten das längere Ende übrig.
        let h = d.bundle("", &[new], "Neu").unwrap();
        assert_eq!((d.model.inside(g), d.model.inside(h)), (vec![l[5], l[3]], vec![new]));
        d.edit("", |m| m.take_out(&[l[5], l[3]]));
        assert!(d.model.group(g).is_none() && d.model.group(h).is_some());
        d.unbundle("", h);
        assert!(d.model.groups.is_empty());
        d.undo();
        d.undo();
        assert_eq!(d.model.inside(g), [l[5], l[3]]);
        let m: Model = serde_json::from_value(serde_json::to_value(&d.model).unwrap()).unwrap();
        assert!(m == d.model);
    }
    #[test]
    fn crowded_folders_take_what_lies_between() {
        let mut d = Design::default();
        let a = boxed(&mut d, 0.0);
        let f = fillet(&mut d, a);
        let w = step(&mut d, json!({"type": "move", "bodies": [[a, 0]], "shift": [0, 0, 5]}));
        // Alles hängt an `a`: Der erste kann nicht nach hinten. Der letzte rückt aber vor, wenn nichts dagegen spricht.
        let g = d.bundle("", &[a, w], "").unwrap();
        let v = d.model.inside(g);
        assert!(v.contains(&a) && v.contains(&w) && d.error(f).is_none() && d.error(w).is_none());
    }
    #[test]
    fn relations_reach_over_several_steps() {
        let mut d = Design::default();
        let (a, b) = (boxed(&mut d, 0.0), boxed(&mut d, 30.0));
        let f = fillet(&mut d, a);
        let j = step(&mut d, json!({"type": "combine", "target": [a, 0], "tools": [[b, 0]], "op": "join"}));
        let set = |v: &[u32]| v.iter().copied().collect::<BTreeSet<_>>();
        assert_eq!(d.kin(&[j]), Kin { bases: set(&[a, b]), heirs: set(&[]) });
        assert_eq!(d.kin(&[a]), Kin { bases: set(&[]), heirs: set(&[f, j]) });
        // Flächen der Rundung sind ihr zuzuordnen.
        let lit = faces_of(&d.state(), &[f]);
        assert_eq!((lit.len(), lit[0].0, lit[0].1.len()), (1, BodyId(a, 0), 1));
        assert_eq!((d.changed(f), d.changed(b)), (vec![BodyId(a, 0)], vec![BodyId(b, 0)]));
        // Ohne den zweiten Quader scheitert das Vereinen, ohne den ersten auch die Rundung.
        assert_eq!((d.doomed(&[b]), d.doomed(&[a]), d.doomed(&[f])), (vec![j], vec![f, j], vec![]));
        d.edit("", |m| m.step_mut(j).unwrap().off = true);
        assert_eq!(d.doomed(&[b]), [j]);
        assert!(d.model.steps.len() == 4);
    }
    #[test]
    fn copies_get_their_own_ties() {
        let mut d = Design::default();
        d.edit("", |m| m.params = vec![Param { name: "lang".into(), expr: "basis * 2".into(), note: String::new() }, Param { name: "basis".into(), expr: "6".into(), note: String::new() }, Param { name: "rest".into(), expr: "1".into(), note: String::new() }]);
        let a = step(&mut d, json!({"type": "primitive", "shape": "box", "size": ["lang", 10, 10], "op": "new"}));
        let f = fillet(&mut d, a);
        d.edit("", |m| m.look_mut(BodyId(a, 0)).color = Some([9, 8, 7]));
        let v = volume(&d);
        let both = d.pick_up(&[a, f]);
        let new = d.put_down("", &both, true);
        // Die neue Rundung sitzt am neuen Quader.
        assert_eq!((new.len(), ties::roots(&d.model.step(new[1]).unwrap().kind), d.errors.iter().flatten().count()), (2, vec![new[0]], 0));
        assert!((volume(&d) - 2.0 * v).abs() < 1e-6);
        assert_eq!(d.model.look(BodyId(new[0], 0)).unwrap().color, Some([9, 8, 7]));
        // In einem anderen Modell kommen Grundlagen und Parameter mit, und nur die nötigen.
        let only = d.pick_up(&[f]);
        let mut o = Design::default();
        boxed(&mut o, 90.0);
        boxed(&mut o, 120.0);
        let was = volume(&o);
        assert_eq!((only.len(), o.put_down("", &only, false).len()), (1, 2));
        assert_eq!(o.model.params.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["lang", "basis"]);
        assert!((volume(&o) - was - v).abs() < 1e-6 && o.errors.iter().all(|e| e.is_none()));
        o.undo();
        assert_eq!((o.model.steps.len(), o.model.params.len()), (2, 0));
    }
    #[test]
    fn fillets_turn_into_chamfers_and_back() {
        let mut d = Design::default();
        let a = boxed(&mut d, 0.0);
        let f = fillet(&mut d, a);
        let v = volume(&d);
        d.replace("", f, turned(&d.model.step(f).unwrap().kind).unwrap()).unwrap();
        assert!((volume(&d) - 995.0).abs() < 1e-6);
        d.replace("", f, turned(&d.model.step(f).unwrap().kind).unwrap()).unwrap();
        assert!((volume(&d) - v).abs() < 1e-9 && turned(&d.model.step(a).unwrap().kind).is_none());
        // Folgen kleiner Änderungen sind eine, ein Fehler lässt alles beim Alten.
        let n = d.changes();
        for r in ["2", "3", "900", "3"] {
            let Kind::Fillet { edges, .. } = d.model.step(f).unwrap().kind.clone() else { unreachable!() };
            assert_eq!(d.adjust("Maße", f, Kind::Fillet { edges, r: r.into(), r2: None }).is_ok(), r != "900", "{r}");
        }
        assert_eq!(d.changes(), n + 1);
        d.undo();
        assert!((volume(&d) - v).abs() < 1e-9);
        d.refresh();
        assert!((volume(&d) - v).abs() < 1e-9 && d.spent.len() == 2);
    }
    #[test]
    fn steps_know_their_component() {
        let mut d = Design::default();
        let (a, b) = (boxed(&mut d, 0.0), boxed(&mut d, 30.0));
        let f = fillet(&mut d, a);
        assert_eq!(d.homes(), vec![Vec::<u32>::new(); 3]);
        d.edit("", |m| {
            for (id, b) in [(70, a), (71, b)] {
                m.asm.comps.push(crate::asm::Comp::new(id, String::new(), vec![BodyId(b, 0)]));
            }
        });
        assert_eq!((d.homes(), f), (vec![vec![70], vec![71], vec![70]], f));
    }
}
