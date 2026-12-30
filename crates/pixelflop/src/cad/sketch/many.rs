//! Mehrere Stellen vorauswählen und gemeinsam bemaßen: Kreise und Vielecke um mehrere Mitten, mehrere Ecken auf einmal.

use super::*;

impl SketchEdit {
    /// Werkzeuge, die eine Mitte und eine Größe brauchen und deshalb mehrere Mitten sammeln können.
    pub(super) fn gathers(&self) -> bool {
        matches!(self.tool, CadCmd::DrawCircle | CadCmd::DrawPolygon | CadCmd::DrawRectMid)
    }
    /// Setzt jeder Klick gerade eine weitere Mitte?
    pub(super) fn collects(&self) -> bool {
        self.gathers() && self.opt.many && self.pts.len() == 1
    }
    /// Vorschau mit der zuletzt benutzten Größe, bis eine andere getippt oder gezogen wird.
    pub(super) fn seat(&mut self) {
        let d = self.reach[usize::from(self.tool == CadCmd::DrawRectMid)];
        self.cur = self.pts.first().map(|c| Snap { p: add2(c.p, d), ..Default::default() });
    }
    /// Legt die führende Mitte an eine andere Stelle, die Größe bleibt.
    pub(super) fn move_to(&mut self, c: Snap) {
        let Some(old) = self.pts.first().map(|p| p.p) else { return };
        self.pts[0] = c;
        self.cur = self.cur.map(|q| Snap { p: add2(c.p, sub2(q.p, old)), ..Default::default() });
    }
    /// Liegt der Zeiger am Rand der führenden Form?
    pub(super) fn on_rim(&self, eye: &Eye, m: Pos2) -> bool {
        let (Some(c), Some(q), Some(at)) = (self.pts.first(), self.cur.map(|q| self.aim(q)), eye.on(m, &self.frame)) else { return false };
        let (d, e) = (sub2(q.p, c.p), sub2(at, c.p));
        let off = if self.tool == CadCmd::DrawRectMid {
            let [x, y] = [e[0].abs() - d[0].abs(), e[1].abs() - d[1].abs()];
            if x.max(y) > 0.0 { x.max(0.0).hypot(y.max(0.0)) } else { -x.max(y) }
        } else {
            (len2(e) - len2(d)).abs()
        };
        off < eye.px() * 9.0
    }
    /// Nimmt einen weiteren vorhandenen Punkt als Mitte dazu oder wieder heraus. Mit `any` darf es jede Stelle sein.
    pub(super) fn gather(&mut self, s: Snap, any: bool) -> bool {
        if !self.gathers() || self.pts.len() != 1 || self.pin && !self.opt.many || !(any || self.opt.many || matches!(s.to, To::Point(_))) {
            return false;
        }
        let same = |a: &Snap| dist2(a.p, s.p) < 1e-9;
        if let Some(i) = self.more.iter().position(same) {
            self.more.remove(i);
        } else if same(&self.pts[0]) {
            match self.more.pop() {
                Some(p) => self.move_to(p),
                None => return false,
            }
        } else {
            self.more.push(self.pts[0]);
            self.move_to(s);
        }
        true
    }
    /// Beginnt mit schon gewählten Punkten als Mitten.
    pub(super) fn start_at(&mut self, ids: &[Id]) {
        let mut v: Vec<Snap> = ids.iter().filter(|i| self.sk.points.contains_key(i)).map(|i| Snap { p: self.sk.pt(*i), to: To::Point(*i), ..Default::default() }).collect();
        let Some(last) = v.pop() else { return };
        self.pts = vec![last];
        // Ein brauchbarer Anfangswert, bis die Maus oder eine Zahl die Größe bestimmt.
        self.seat();
        self.more = v;
    }
    /// So viele Mitten sind gewählt.
    pub fn centers(&self) -> usize {
        self.pts.len().min(1) + self.more.len()
    }

    /// Verrunden und Abschrägen in der Skizze.
    pub(super) fn corners(&self) -> bool {
        matches!(self.tool, CadCmd::Round | CadCmd::Bevel)
    }
    /// Die beiden Geraden, die an einem Punkt zusammentreffen.
    pub(super) fn meet(sk: &Sketch, p: Id) -> Option<[Id; 2]> {
        let v: Vec<Id> = sk.curves.keys().copied().filter(|c| sk.line(*c).is_some() && sk.ends(*c).is_some_and(|e| e.contains(&p))).collect();
        v.try_into().ok()
    }
    /// Klick des Eckenwerkzeugs: eine Ecke oder nacheinander ihre beiden Linien.
    pub(super) fn corner(&mut self, hit: Option<Id>) {
        let Some(i) = hit else { return };
        if self.sk.points.contains_key(&i) {
            if Self::meet(&self.sk, i).is_some() {
                flip(&mut self.sel, i);
            } else {
                self.fail = Some(Error::Pick);
            }
            return;
        }
        if self.sk.line(i).is_none() {
            return;
        }
        let other = self.sel.iter().copied().find(|j| *j != i && self.sk.line(*j).is_some());
        match other {
            None => flip(&mut self.sel, i),
            Some(j) => {
                self.sel.retain(|x| *x != j);
                match self.sk.corner(i, j).filter(|p| Self::meet(&self.sk, *p).is_some()) {
                    Some(p) => if !self.sel.contains(&p) { self.sel.push(p) },
                    None => self.fail = Some(Error::Pick),
                }
            }
        }
    }
    fn corner_size(&self) -> Num {
        if self.typed[0].is_empty() { self.opt.size.clone() } else { Num(self.typed[0].clone()) }
    }
    /// Skizze mit allen gewählten Ecken und die Kurven, die dabei entstehen.
    pub(super) fn corner_try(&self) -> Result<(Sketch, Vec<Id>), Error> {
        let (size, bevel) = (self.corner_size(), self.tool == CadCmd::Bevel);
        let x = size.get(&self.vars)?;
        let mut s = self.sk.clone();
        let mut made = vec![];
        for p in self.sel.iter().filter(|i| self.sk.points.contains_key(i)) {
            let [l, m] = Self::meet(&s, *p).ok_or(Error::Pick)?;
            let c = s.round_corner(l, m, x, bevel)?;
            // Eine Formel soll im Maß stehen bleiben.
            if let Some(Rule::Dim { value, .. }) = s.rules.values_mut().find(|r| matches!(r, Rule::Dim { gauge: Gauge::Radius(i), .. } if *i == c)) {
                *value = size.clone();
            }
            made.push(c);
        }
        // Schrägen an verschieden spitzen Ecken sind verschieden lang und bleiben für sich.
        let len = |i: &Id| if bevel { s.line(*i).map_or(0.0, |l| dist2(l.0, l.1)) } else { 0.0 };
        if made.iter().all(|i| (len(i) - len(&made[0])).abs() < 1e-6) {
            s.tie(&made);
        }
        s.solve(&self.vars)?;
        Ok((s, made))
    }
    pub(super) fn corner_apply(&mut self) {
        let size = self.corner_size();
        let r = self.corner_try();
        if self
            .change(|s, _| {
                *s = r?.0;
                Ok(())
            })
            .is_some()
        {
            self.opt.size = size;
            self.typed = Default::default();
            self.sel.clear();
        }
    }
    pub(super) fn corner_ui(&mut self, ui: &mut Ui) {
        let name = if self.tool == CadCmd::Round { t("Radius", "Radius") } else { t("Breite", "Width") };
        let mut n = self.corner_size();
        if super::super::form::num_field(ui, name, &mut n, &self.vars, "mm", &mut false) {
            self.opt.size = n;
            self.typed[0].clear();
        }
        let count = self.sel.iter().filter(|i| self.sk.points.contains_key(i)).count();
        if count == 0 {
            hint(ui, t("Eine oder mehrere Ecken anklicken. Das Maß gilt für alle und lässt sich bis zum Schluss ändern.", "Click one or more corners. The size applies to all of them and can be changed until the end."));
            return;
        }
        ui.label(t("{} gewählt", "{} selected").replace("{}", &count.to_string()));
        let bad = self.corner_try().err();
        if let Some(e) = &bad {
            ui.label(RichText::new(msg(e.message(de()))).size(12.0).color(tk().danger));
        }
        ui.add_enabled_ui(bad.is_none(), |ui| {
            if crate::widgets::primary(ui, t("Anwenden", "Apply")).clicked() {
                self.corner_apply();
            }
        });
    }
    /// Gibt der Auswahl wieder ein eigenes Maß.
    pub fn leave(&mut self) {
        let ids = self.sel.clone();
        self.change(|s, v| {
            s.part(&ids);
            s.solve(v)
        });
    }
}
