//! Körper als Ganzes: welche Schritte ihn gebaut haben, ihn samt diesen Schritten entfernen oder ohne sie behalten.

use crate::model::{Blob, Design, Kind, Look, Model, uses};
use crate::refs::BodyId;
use crate::skin::{Grain, Skin};
use crate::solid::Solid;
use std::collections::BTreeSet;
use std::sync::Arc;

/// Ein Körper zum Mitnehmen, auch in ein anderes Modell.
#[derive(Clone, Debug)]
pub struct Loose {
    pub look: Look,
    pub solid: Arc<Solid>,
    /// Bild der eigenen Textur.
    pub image: Option<Blob>,
}

impl Design {
    /// Schritte, die einen dieser Körper erzeugt oder verändert haben, auch über Körper, die darin aufgegangen sind.
    /// Mit den Skizzen und Ebenen, auf denen sie beruhen, in der Reihenfolge des Verlaufs.
    pub fn traces(&self, bodies: &[BodyId]) -> Vec<u32> {
        let steps = &self.model.steps;
        let end = self.model.upto.unwrap_or(steps.len()).min(steps.len());
        let mut want: BTreeSet<BodyId> = bodies.iter().copied().collect();
        let mut found: BTreeSet<u32> = BTreeSet::new();
        for i in (0..end).rev().filter(|i| !steps[*i].off) {
            let (a, b) = (if i > 0 { self.after(i - 1) } else { Arc::default() }, self.after(i));
            let was = |id: BodyId| a.body(id).ok().map(|x| &x.solid);
            let hit = b.bodies.iter().any(|x| want.contains(&x.id) && was(x.id).is_none_or(|o| !Arc::ptr_eq(o, &x.solid)));
            if hit {
                found.insert(steps[i].id);
                // Was in diesem Schritt verschwindet, steckt jetzt in dem Körper.
                want.extend(a.bodies.iter().map(|x| x.id).filter(|id| b.body(*id).is_err()));
            }
        }
        let mut open: Vec<u32> = found.iter().copied().collect();
        while let Some(id) = open.pop() {
            for u in self.model.step(id).map(|s| uses(&s.kind)).unwrap_or_default() {
                let base = self.model.step(u).is_some_and(|s| matches!(s.kind, Kind::Sketch { .. } | Kind::Plane { .. } | Kind::Axis { .. } | Kind::Point { .. }));
                if base && found.insert(u) {
                    open.push(u);
                }
            }
        }
        steps.iter().map(|s| s.id).filter(|i| found.contains(i)).collect()
    }
    /// Das Modell ohne diese Körper und ohne die Schritte, die nur ihnen dienen.
    /// Kein Ergebnis, wenn andere Körper darauf aufbauen.
    pub fn without(&self, bodies: &[BodyId]) -> Option<Model> {
        let mut gone = self.traces(bodies);
        if gone.is_empty() {
            return None;
        }
        // Skizzen und Ebenen, die noch jemand braucht, bleiben.
        while let Some(i) = gone.iter().position(|id| {
            let base = self.model.step(*id).is_some_and(|s| matches!(s.kind, Kind::Sketch { .. } | Kind::Plane { .. } | Kind::Axis { .. } | Kind::Point { .. }));
            base && self.users(*id).iter().any(|u| !gone.contains(u))
        }) {
            gone.remove(i);
        }
        let mut m = self.model.clone();
        let end = m.upto.map(|u| m.steps.iter().take(u).filter(|s| !gone.contains(&s.id)).count());
        m.steps.retain(|s| !gone.contains(&s.id));
        m.upto = end;
        m.looks.retain(|l| !bodies.contains(&l.body));
        m.asm.comps.iter_mut().for_each(|c| c.bodies.retain(|b| !bodies.contains(b)));
        let empty: Vec<u32> = m.asm.comps.iter().filter(|c| c.of.is_none() && c.bodies.is_empty()).map(|c| c.id).collect();
        empty.into_iter().for_each(|c| m.asm.remove(c));
        let new = Design::new(m);
        // Alle anderen Körper müssen genauso dastehen wie vorher, und kein Schritt darf neu scheitern.
        let (old, st) = (self.state(), new.state());
        let rest: Vec<_> = old.bodies.iter().filter(|b| !bodies.contains(&b.id)).collect();
        let same = rest.len() == st.bodies.len()
            && rest.iter().all(|b| {
                st.body(b.id).is_ok_and(|n| {
                    let (x, y) = (b.solid.mass().volume, n.solid.mass().volume);
                    let (p, q) = (b.solid.bounds(), n.solid.bounds());
                    (x - y).abs() <= 1e-6 * x.abs().max(1.0) && (0..3).all(|k| (p.min[k] - q.min[k]).abs() < 1e-6 && (p.max[k] - q.max[k]).abs() < 1e-6)
                })
            });
        let sane = new.model.steps.iter().all(|s| new.error(s.id).is_none() || self.error(s.id).is_some());
        (same && sane).then_some(new.model)
    }
    /// Der Körper in seiner jetzigen Form, mit Namen und Aussehen.
    pub fn loose(&self, b: BodyId, name: String) -> Option<Loose> {
        let solid = self.state().body(b).ok()?.solid.clone();
        let look = Look { name, ..self.model.look(b).cloned().unwrap_or_default() };
        let image = if let Some(Skin { grain: Grain::Image(i), .. }) = &look.skin { self.model.blobs.get(i).cloned() } else { None };
        Some(Loose { look, solid, image })
    }
    /// Behält die Körper als feste Form und nimmt ihre Schritte heraus. Kein Ergebnis, wenn andere Körper diese Schritte brauchen.
    pub fn bake(&mut self, label: &str, bodies: &[(BodyId, String)]) -> Option<Vec<BodyId>> {
        let ids: Vec<BodyId> = bodies.iter().map(|b| b.0).collect();
        let free: Vec<(BodyId, Loose)> = bodies.iter().filter_map(|(b, n)| Some((*b, self.loose(*b, n.clone())?))).collect();
        let clean = self.without(&ids)?;
        let faces = self.model.paints.clone();
        Some(self.edit(label, |m| {
            *m = clean;
            free.into_iter()
                .map(|(old, l)| {
                    let new = m.insert(l);
                    m.paints.retain(|p| p.face.body != old);
                    m.paints.extend(faces.iter().filter(|p| p.face.body == old).cloned().map(|mut p| {
                        p.face.body = new;
                        p
                    }));
                    new
                })
                .collect()
        }))
    }
}
impl Model {
    /// Legt einen mitgebrachten Körper als feste Form ab.
    pub fn insert(&mut self, l: Loose) -> BodyId {
        let blob = self.id();
        self.blobs.insert(blob, Blob::Mesh(l.solid));
        let body = BodyId(self.push(Kind::Mesh { blob }), 0);
        let mut look = Look { body, ..l.look };
        if let Some(Skin { grain: Grain::Image(i), .. }) = &mut look.skin {
            match l.image {
                Some(b) => {
                    *i = self.id();
                    self.blobs.insert(*i, b);
                }
                None => look.skin = None,
            }
        }
        self.looks.push(look);
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn step(d: &mut Design, v: serde_json::Value) -> u32 {
        d.add("", serde_json::from_value(v).unwrap()).unwrap()
    }
    fn boxed(x: f64) -> serde_json::Value {
        json!({"type": "primitive", "shape": "box", "at": [x, 0, 0], "size": [10, 10, 10], "op": "new"})
    }
    #[test]
    fn steps_of_a_body_are_found_and_removed() {
        let mut d = Design::new(Model::default());
        let a = step(&mut d, boxed(0.0));
        let b = step(&mut d, boxed(30.0));
        let c = step(&mut d, boxed(5.0));
        let ids: Vec<BodyId> = [a, b, c].map(|i| BodyId(i, 0)).to_vec();
        let j = step(&mut d, json!({"type": "combine", "target": ids[0], "tools": [ids[2]], "op": "join"}));
        // Der dritte Quader steckt im ersten.
        assert_eq!((d.traces(&ids[..1]), d.traces(&ids[1..2])), (vec![a, c, j], vec![b]));
        let m = d.without(&ids[..1]).unwrap();
        assert_eq!(m.steps.iter().map(|s| s.id).collect::<Vec<_>>(), [b]);
        let volume = |d: &Design| d.state().bodies.iter().map(|b| b.solid.mass().volume).sum::<f64>();
        let was = volume(&d);
        d.edit("", |m| m.look_mut(ids[0]).color = Some([1, 2, 3]));
        let new = d.bake("", &[(ids[0], "Fest".into())]).unwrap();
        assert_eq!((d.model.steps.len(), d.model.look(new[0]).unwrap().name.as_str(), d.model.look(new[0]).unwrap().color), (2, "Fest", Some([1, 2, 3])));
        assert!((volume(&d) - was).abs() < 1e-6);
        d.undo();
        assert_eq!(d.model.steps.len(), 4);
    }
    #[test]
    fn shared_steps_stay() {
        let mut d = Design::new(Model::default());
        let a = step(&mut d, boxed(0.0));
        // Ein Muster aus demselben Quader: Der zweite Körper braucht den ersten.
        step(&mut d, json!({"type": "move", "bodies": [BodyId(a, 0)], "shift": [40, 0, 0], "copy": true}));
        assert_eq!(d.state().bodies.len(), 2);
        assert!(d.without(&[BodyId(a, 0)]).is_none());
        assert!(d.bake("", &[(BodyId(a, 0), "Fest".into())]).is_none() && d.model.steps.len() == 2);
    }
}
