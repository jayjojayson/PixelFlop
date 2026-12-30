//! Eingabefelder: am Ort der Form, die gerade entsteht, und in der Box am rechten Rand.
//! Eine mit gedrückter Taste aufgezogene Form bleibt nach dem Loslassen offen, bis sie bestätigt wird.

use super::*;
use crate::cad::form::num_edit;

impl SketchEdit {
    /// Steht eine Form da, die nur noch bestätigt werden muss?
    pub fn pending(&self) -> bool {
        self.pin || self.collects() || (self.corners() && !self.sel.is_empty()) || (self.tool == CadCmd::Shift && self.plan.moved())
    }
    /// Übernimmt eine Form, die noch auf ihre Bestätigung wartet.
    pub fn settle(&mut self) {
        if self.pin || self.collects() {
            self.enter(true);
        } else if self.corners() && !self.sel.is_empty() {
            self.corner_apply();
        } else if self.tool == CadCmd::Shift && self.plan.moved() && !self.sel.is_empty() {
            self.plan_apply();
        }
    }
    /// Lässt eine aufgezogene Form mit offenen Feldern stehen, statt sie gleich abzuschließen.
    pub(super) fn hold(&mut self, s: Snap) {
        let last = self.pts.len() + 1 == self.needs();
        if last && !self.fields().is_empty() {
            self.cur = Some(s);
            self.pin = true;
            self.field = 0;
        } else {
            self.click(s, None);
        }
    }
    /// Bleibt der Zeigerpunkt stehen, wenn die Maus die Ansicht verlässt?
    pub(super) fn keeps(&self) -> bool {
        !self.pts.is_empty() || (self.corners() && !self.sel.is_empty())
    }
    /// Feld unter dem Zeiger. Felder, die dem Zeiger folgen, zählen erst, wenn die Form steht.
    pub(super) fn box_at(&self, m: Pos2, eye: &Eye) -> Option<usize> {
        // Ein einziges Feld ist schon aktiv, der Klick setzt dann die nächste Mitte darunter.
        if self.collects() && self.boxes.len() == 1 {
            return None;
        }
        let i = self.boxes.iter().position(|b| (b.1 || self.pin || self.collects()) && b.0.contains(m))?;
        // Bei kurzen Linien und kleinen Formen läge das Feld immer unter dem Zeiger: Der Klick gehört dann der Form.
        let near = !self.pts.is_empty() && !self.pin && !self.collects() && {
            let spot = eye.on(m, &self.frame).and_then(|q| self.field_spot(i, q, eye));
            spot.is_some_and(|s| Rect::from_center_size(s, self.boxes[i].0.size()).expand(8.0).contains(m))
        };
        (!near).then_some(i)
    }
    /// Fensterpunkt eines Eingabefelds, für Tests.
    pub fn box_spot(&self, i: usize) -> Option<Pos2> {
        self.boxes.get(i).map(|b| b.0.center())
    }
    /// Eine Zeile mit eigenem Zwischenspeicher: Der Text gilt erst, wenn das Feld verlassen oder bestätigt wird.
    /// `live` meldet auch jeden Zwischenstand.
    fn line_ui(&mut self, ui: &mut Ui, key: &str, name: &str, now: &str, unit: &str, live: bool) -> Option<(String, bool)> {
        let mine = self.draft.as_ref().is_some_and(|d| d.0 == key);
        let mut n = Num(if mine { self.draft.as_ref().map(|d| d.1.clone()).unwrap_or_default() } else { now.to_string() });
        // Ein leeres Feld ist keine falsche Eingabe.
        let x = num_edit(ui, name, &mut n, &self.vars, unit, false);
        if x.gained_focus() {
            super::super::form::mark_all(ui, &x, &n.0);
        }
        if x.changed() {
            self.draft = Some((key.into(), n.0.clone()));
            if live {
                return Some((n.0, false));
            }
        }
        if x.lost_focus() {
            let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
            let text = self.draft.take().filter(|d| d.0 == key).map(|d| d.1);
            if esc {
                return None;
            }
            if text.is_some() || (live && enter) {
                return Some((text.unwrap_or_default(), enter));
            }
        }
        None
    }
    /// Die Felder der entstehenden Form noch einmal rechts, dort bleiben sie stehen.
    pub(super) fn fields_ui(&mut self, ui: &mut Ui) {
        if self.pts.is_empty() || self.cur.is_none() {
            return;
        }
        for (i, name) in self.fields().into_iter().enumerate() {
            let c = self.cur.map(|c| self.aim(c)).unwrap_or_default();
            let now = if self.typed[i].is_empty() { show((self.live(i, &c) * 100.0).round() / 100.0) } else { self.typed[i].clone() };
            let key = format!("feld{i}");
            if let Some((text, enter)) = self.line_ui(ui, &key, name, &now, self.unit(name), true) {
                self.field = i;
                if self.draft.is_some() || !text.is_empty() {
                    self.typed[i] = text;
                }
                if enter {
                    self.enter(true);
                    return;
                }
            }
        }
        // Zum Durchmesser gehört hier auch der Radius.
        if self.fields().first() == Some(&t("Durchmesser", "Diameter")) && !self.typed[0].contains(['*', '/', '(']) {
            let c = self.cur.map(|c| self.aim(c)).unwrap_or_default();
            let r = Num(self.typed[0].clone()).get(&self.vars).unwrap_or_else(|_| self.live(0, &c)) / 2.0;
            if let Some((text, enter)) = self.line_ui(ui, "radius", t("Radius", "Radius"), &show((r * 100.0).round() / 100.0), "mm", true) {
                let n = Num(text);
                if let Ok(r) = n.get(&self.vars) {
                    self.field = 0;
                    self.typed[0] = show(r * 2.0);
                }
                if enter {
                    self.enter(true);
                    return;
                }
            }
        }
        if crate::widgets::primary(ui, t("Form übernehmen", "Finish shape")).on_hover_text(t("Eingabe", "Enter")).clicked() {
            self.enter(true);
        }
    }
    pub(super) fn unit(&self, name: &str) -> &'static str {
        if name == t("Winkel", "Angle") { "°" } else if name == t("Fülle", "Fullness") { "" } else { "mm" }
    }
    /// Setzt ein Maß an allen genannten Kurven, als eine Änderung.
    pub fn set_sizes(&mut self, gauges: &[Gauge], text: &str) {
        if let [g] = gauges {
            return self.set_size(*g, text);
        }
        let n = Num(text.trim().to_string());
        let list = gauges.to_vec();
        self.change(|s, v| {
            for g in list {
                if n.0.is_empty() {
                    s.loosen(&g);
                } else if (s.measure(&g) - n.get(v)?).abs() > 1e-7 || s.sized(&g).is_none() && s.sized_twin(&g).is_none() {
                    match s.resize(g, n.clone(), v) {
                        Err(Error::Redundant) if (s.measure(&g) - n.get(v)?).abs() < 1e-6 => {}
                        x => x?,
                    }
                }
            }
            Ok(())
        });
    }
    /// Maße der Auswahl zum Ändern: Länge und Winkel, Durchmesser und Radius.
    pub(super) fn sizes_ui(&mut self, ui: &mut Ui) {
        let lines: Vec<Id> = self.sel.iter().copied().filter(|i| *i > AXIS_Y && self.sk.line(*i).is_some()).collect();
        let round: Vec<Id> = self.sel.iter().copied().filter(|i| matches!(self.sk.curves.get(i).map(|c| &c.shape), Some(Sk::Circle { .. } | Sk::Arc { .. }))).collect();
        let mut rows: Vec<(&'static str, Vec<Gauge>, &'static str)> = vec![];
        if !lines.is_empty() {
            rows.push((t("Länge", "Length"), lines.iter().filter_map(|i| self.sk.ends(*i)).map(|e| Gauge::Dist(e[0], e[1])).collect(), "mm"));
            // Waagerechte und senkrechte Linien haben ihren Winkel schon.
            if let ([l], false) = (&lines[..], self.sk.rules.values().any(|r| matches!(r, Rule::Horizontal(i) | Rule::Vertical(i) if lines.contains(i)))) {
                rows.push((t("Winkel", "Angle"), vec![Gauge::Angle(*l, AXIS_X, false)], "°"));
            }
        }
        if !round.is_empty() {
            rows.push((t("Durchmesser", "Diameter"), round.iter().map(|i| Gauge::Diameter(*i)).collect(), "mm"));
            rows.push((t("Radius", "Radius"), round.iter().map(|i| Gauge::Radius(*i)).collect(), "mm"));
        }
        for (name, g, unit) in rows {
            let v: Vec<f64> = g.iter().map(|g| (self.sk.measure(g) * 1000.0).round() / 1000.0).collect();
            let now = if v.iter().all(|x| (x - v[0]).abs() < 1e-6) { show(v[0]) } else { String::new() };
            let key = format!("{name}{:?}", self.sel);
            if let Some((text, _)) = self.line_ui(ui, &key, name, &now, unit, false) {
                self.set_sizes(&g, &text);
            }
        }
        // Zusammen angelegte Kreise ändern sich gemeinsam, bis man sie trennt.
        let some = self.sel.iter().copied().find(|i| self.sk.curves.contains_key(i));
        let all = some.map(|i| self.sk.twins(i)).unwrap_or_default();
        if all.len() > 1 {
            let rest = all.iter().filter(|i| !self.sel.contains(i)).count();
            if rest > 0 {
                hint(ui, &t("Gehört zu einer Gruppe: {} weitere ändern sich mit.", "Part of a group: {} more change along.").replace("{}", &rest.to_string()));
            }
            ui.horizontal_wrapped(|ui| {
                if rest > 0 && ui.button(t("Gruppe wählen", "Select group")).clicked() {
                    self.sel = all.clone();
                }
                if ui.button(t("Aus Gruppe lösen", "Detach from group")).on_hover_text(t("Danach hat die Auswahl wieder ein eigenes Maß.", "The selection then has a size of its own again.")).clicked() {
                    self.leave();
                }
            });
        }
    }
}
