//! Seiten eines Dokuments. Jede Seite ist eine Zeichenfläche; hier stehen Reihenfolge, Anordnung, verkettete Textrahmen und Seitenzahlen.

use crate::buffer::{IRect, Rgba};
use crate::document::{Board, Document, Layer, LayerId, LayerKind, size_ok};
use crate::io::book::Sheets;
use crate::shape::{Anchor, SubPath};
use crate::text::{Chain, Flow, TextSpec};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Angaben, die für alle Seiten gelten.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    /// Doppelseiten wie in einem Buch, die erste Seite steht allein rechts.
    pub facing: bool,
    /// Beschnitt in Millimetern.
    pub bleed: f32,
    /// Seitenrand in Millimetern: oben, außen, unten, innen.
    pub margin: [f32; 4],
    /// Verteilung auf Bögen bei der Ausgabe
    pub sheets: Sheets,
}
impl Default for Book {
    fn default() -> Self {
        Self { facing: false, bleed: 3.0, margin: [15.0; 4], sheets: Sheets::Single }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub id: LayerId,
    pub name: String,
    pub rect: IRect,
    pub color: Option<Rgba>,
}

fn block(r: [f32; 4]) -> Vec<SubPath> {
    vec![SubPath { anchors: [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]].map(Anchor::corner).to_vec(), closed: true, op: None }]
}

impl Document {
    pub fn mm(&self, v: f32) -> f32 {
        v * self.dpi / 25.4
    }
    /// Alle Seiten in ihrer Reihenfolge. Ohne Zeichenflächen gibt es keine.
    pub fn pages(&self) -> Vec<Page> {
        self.layers.iter().filter_map(|l| l.board.map(|b| Page { id: l.id, name: l.name.clone(), rect: b.rect, color: b.color })).collect()
    }
    /// Nummer der Seite, auf der die aktive Ebene liegt.
    pub fn page_now(&self) -> Option<usize> {
        self.layers.iter().filter(|l| l.board.is_some()).position(|l| l.find(self.active))
    }
    fn page_slot(&self, nr: usize) -> Option<usize> {
        self.layers.iter().enumerate().filter(|l| l.1.board.is_some()).nth(nr).map(|l| l.0)
    }
    /// Macht aus dem Bild ein Dokument mit einer Seite.
    pub fn start_pages(&mut self, name: &str) {
        self.book.get_or_insert_with(Default::default);
        if self.pages().is_empty() {
            let kids = std::mem::take(&mut self.layers);
            let mut l = Layer::group(name, kids);
            l.board = Some(Board { rect: self.rect(), color: Some([255; 4]) });
            if l.children().is_some_and(Vec::is_empty) {
                self.active = l.id;
                self.selected = vec![l.id];
            }
            self.layers = vec![l];
        }
    }
    /// Neue Seite hinter Seite `after`, gleich groß wie diese; `copy` nimmt ihren Inhalt mit.
    pub fn add_page(&mut self, after: usize, name: &str, copy: bool) -> Option<LayerId> {
        self.start_pages(name);
        let i = self.page_slot(after.min(self.pages().len() - 1))?;
        let src = &self.layers[i];
        let mut l = if copy { src.duplicate() } else { Layer::group("", vec![]) };
        (l.name, l.board) = (name.into(), src.board);
        let id = l.id;
        let old = self.layers.clone();
        self.layers.insert(i + 1, l);
        if !self.arrange_pages() {
            self.layers = old;
            return None;
        }
        self.select_layer(id);
        Some(id)
    }
    pub fn move_page(&mut self, from: usize, to: usize) -> bool {
        let (Some(a), Some(b)) = (self.page_slot(from), self.page_slot(to)) else { return false };
        if a == b {
            return false;
        }
        let l = self.layers.remove(a);
        self.layers.insert(b, l);
        self.arrange_pages()
    }
    pub fn delete_page(&mut self, nr: usize) -> bool {
        let Some(i) = self.page_slot(nr).filter(|_| self.pages().len() > 1) else { return false };
        // Verketteter Text rückt in die übrigen Rahmen, statt mit der Seite zu verschwinden.
        let mut lost: Vec<TextSpec> = vec![];
        self.layers[i].walk(&mut |l| if let LayerKind::Text(t) = &l.kind { if t.chain.is_some() { lost.push(t.clone()) } });
        self.layers.remove(i);
        for t in lost {
            let Some(c) = t.chain else { continue };
            let mut near: Vec<(u32, LayerId)> = vec![];
            for l in self.all_layers() {
                if let LayerKind::Text(o) = &l.kind {
                    near.extend(o.chain.filter(|o| o.story == c.story).map(|o| (o.nr, l.id)));
                }
            }
            near.sort();
            let before = near.iter().rev().find(|n| n.0 < c.nr);
            let Some(at) = before.or(near.first()).map(|n| n.1) else { continue };
            let front = before.is_none();
            if let Some(LayerKind::Text(o)) = self.layer_mut(at).map(|l| &mut l.kind) {
                if front {
                    let mut all = t.clone();
                    all.append(o);
                    (o.text, o.spans, o.pars) = (all.text, all.spans, all.pars);
                } else {
                    o.append(&t);
                }
            }
        }
        let n = self.pages().len();
        if let Some(k) = self.page_slot(nr.min(n - 1)) {
            let id = self.layers[k].id;
            self.select_layer(id);
        }
        self.arrange_pages()
    }
    /// Setzt alle Seiten geordnet nebeneinander und legt die Arbeitsfläche darum.
    pub fn arrange_pages(&mut self) -> bool {
        let p = self.pages();
        if p.is_empty() {
            return false;
        }
        let facing = self.book.is_some_and(|b| b.facing);
        let (w, h) = (p.iter().map(|p| p.rect.w()).max().unwrap_or(1), p.iter().map(|p| p.rect.h()).max().unwrap_or(1));
        let gap = (w.min(h) / 10).max(8);
        // Doppelseiten zählen als ein Feld; die erste Seite steht darin rechts.
        let step = if facing { 2 * w + gap } else { w + gap };
        let fields = if facing { p.len() / 2 + 1 } else { p.len() };
        let cols = ((fields as f32 * (h + gap) as f32 / step as f32 * 1.6).sqrt().ceil() as i32).clamp(1, fields as i32);
        let mut to = vec![];
        for (i, q) in p.iter().enumerate() {
            let (f, side) = if facing { (i.div_ceil(2) as i32, (i as i32 + 1) % 2) } else { (i as i32, 0) };
            // Am Bund stoßen die Seiten auch bei verschiedenen Breiten aneinander.
            let x = f % cols * step + if facing && side == 0 { w - q.rect.w() } else { side * w };
            to.push((x, f / cols * (h + gap)));
        }
        let x0 = to.iter().map(|t| t.0).min().unwrap_or(0);
        let u = p.iter().zip(&to).fold(IRect::EMPTY, |u, (p, t)| u.union(&IRect::from_size(t.0 - x0, t.1, p.rect.w() as u32, p.rect.h() as u32)));
        if !size_ok(u.x1 as u32, u.y1 as u32) {
            return false;
        }
        for (q, t) in p.iter().zip(to) {
            let d = (t.0 - x0 - q.rect.x0, t.1 - q.rect.y0);
            if let Some(l) = self.layer_mut(q.id).filter(|_| d != (0, 0)) {
                l.translate(d.0, d.1);
            }
        }
        let r = IRect::from_size(0, 0, u.x1 as u32, u.y1 as u32);
        if r != self.rect() {
            // Die Seiten liegen schon richtig, nur die Fläche ändert sich.
            self.set_canvas(r, false);
        }
        true
    }
    /// Satzspiegel einer Seite: Seite ohne ihre Ränder. Bei Doppelseiten wechselt der innere Rand die Seite.
    pub fn type_area(&self, nr: usize) -> Option<[f32; 4]> {
        let r = self.pages().get(nr)?.rect;
        let b = self.book.unwrap_or_default();
        let [t, o, u, i] = b.margin.map(|v| self.mm(v));
        let left_page = b.facing && nr % 2 == 1;
        let (l, right) = if left_page { (o, i) } else { (i, o) };
        let a = [r.x0 as f32 + l, r.y0 as f32 + t, r.x1 as f32 - right, r.y1 as f32 - u];
        (a[2] - a[0] > 1.0 && a[3] - a[1] > 1.0).then_some(a)
    }

    // ---- Verkettete Textrahmen ----

    /// Verbindet die Textebenen in dieser Reihenfolge. Absatztext bekommt dabei einen Rahmen bis zum Seitenrand.
    pub fn chain_texts(&mut self, ids: &[LayerId]) -> bool {
        let ok = ids.len() > 1 && ids.iter().all(|i| matches!(self.layer(*i).map(|l| &l.kind), Some(LayerKind::Text(t)) if !matches!(t.flow, Some(Flow::On { .. }))));
        if !ok {
            return false;
        }
        let story = self.fresh_story();
        for (nr, id) in ids.iter().enumerate() {
            self.frame_text(*id);
            let Some(LayerKind::Text(t)) = self.layer_mut(*id).map(|l| &mut l.kind) else { continue };
            t.chain = Some(Chain { story, nr: nr as u32, cont: false, more: false });
        }
        self.reflow();
        true
    }
    /// Gibt einem Text einen Rahmen bis zum Seitenrand, falls er noch keinen hat.
    pub fn frame_text(&mut self, id: LayerId) -> bool {
        let bottom = self.pages().iter().position(|p| self.layer(p.id).is_some_and(|l| l.find(id))).and_then(|n| self.type_area(n)).map_or(self.height as f32, |a| a[3]);
        let Some(l) = self.layer_mut(id) else { return false };
        let LayerKind::Text(t) = &mut l.kind else { return false };
        match t.flow {
            Some(Flow::On { .. }) => return false,
            Some(_) => return true,
            None => {}
        }
        t.to_box();
        let (w, m) = (t.box_width.take().unwrap_or(t.size * 10.0), t.matrix);
        let k = m[2].hypot(m[3]).max(0.01);
        let h = ((bottom - m[5]) / k).max(t.size * 1.5);
        t.flow = Some(Flow::In { path: block([0.0, -t.size * 0.8, w, h]), inset: 0.0 });
        l.rerender();
        true
    }
    /// Umgebendes Rechteck eines Textrahmens.
    pub fn frame_rect(&self, id: LayerId) -> Option<[f32; 4]> {
        let LayerKind::Text(TextSpec { flow: Some(Flow::In { path, .. }), matrix: m, .. }) = &self.layer(id)?.kind else { return None };
        path.iter().flat_map(|s| &s.anchors).map(|a| [m[0] * a.p[0] + m[2] * a.p[1] + m[4], m[1] * a.p[0] + m[3] * a.p[1] + m[5]]).fold(None, |r: Option<[f32; 4]>, p| {
            let r = r.unwrap_or([p[0], p[1], p[0], p[1]]);
            Some([r[0].min(p[0]), r[1].min(p[1]), r[2].max(p[0]), r[3].max(p[1])])
        })
    }
    /// Fläche der Seite, auf der die aktive Ebene liegt.
    pub fn active_page(&self) -> Option<IRect> {
        self.page_now().and_then(|n| self.pages().get(n).map(|p| p.rect))
    }
    fn fresh_story(&self) -> u32 {
        let mut n = 0;
        self.layers.iter().for_each(|l| l.walk(&mut |l| if let LayerKind::Text(t) = &l.kind { n = n.max(t.chain.map_or(0, |c| c.story)) }));
        n + 1
    }
    /// Löst alle Rahmen der Kette. Jeder behält den Text, den er zeigt.
    pub fn unchain(&mut self, id: LayerId) -> bool {
        let Some(LayerKind::Text(TextSpec { chain: Some(c), .. })) = self.layer(id).map(|l| &l.kind) else { return false };
        let story = c.story;
        for l in &mut self.layers {
            l.walk_mut(&mut |l| {
                if let LayerKind::Text(t) = &mut l.kind {
                    if t.chain.is_some_and(|c| c.story == story) {
                        t.chain = None;
                        l.rerender();
                    }
                }
            });
        }
        true
    }
    /// Neuer Rahmen mit den Maßen `r`, in dem der Text von `id` weiterläuft.
    pub fn chain_more(&mut self, id: LayerId, r: [f32; 4], page: Option<LayerId>, name: &str) -> Option<LayerId> {
        let Some(LayerKind::Text(t)) = self.layer(id).map(|l| &l.kind) else { return None };
        if matches!(t.flow, Some(Flow::On { .. })) {
            return None;
        }
        let k = t.matrix[2].hypot(t.matrix[3]).max(0.01);
        let mut n = TextSpec { text: String::new(), spans: vec![], pars: vec![], box_width: None, chain: None, ..t.clone() };
        n.matrix = [k, 0.0, 0.0, k, r[0], r[1]];
        n.flow = Some(Flow::In { path: block([0.0, 0.0, (r[2] - r[0]) / k, (r[3] - r[1]) / k]), inset: 0.0 });
        let old = t.chain;
        let l = Layer::text(name, n);
        let new = l.id;
        match page {
            Some(p) => self.layer_mut(p)?.children_mut()?.push(l),
            None => _ = self.insert_above_active(l),
        }
        match old {
            None => _ = self.chain_texts(&[id, new]),
            Some(c) => {
                for l in &mut self.layers {
                    l.walk_mut(&mut |l| if let LayerKind::Text(t) = &mut l.kind {
                        if let Some(o) = t.chain.as_mut().filter(|o| o.story == c.story && o.nr > c.nr) {
                            o.nr += 1;
                        }
                    });
                }
                if let Some(LayerKind::Text(t)) = self.layer_mut(new).map(|l| &mut l.kind) {
                    t.chain = Some(Chain { story: c.story, nr: c.nr + 1, cont: false, more: false });
                }
                self.reflow();
            }
        }
        self.select_layer(new);
        Some(new)
    }
    /// Hängt so lange Seiten mit einem Rahmen im Satzspiegel an, bis der ganze Text Platz hat. Liefert ihre Zahl.
    pub fn fill_pages(&mut self, id: LayerId, most: usize, page: &str, frame: &str) -> usize {
        let mut at = id;
        // Am Ende der Kette weitermachen
        if let Some(LayerKind::Text(TextSpec { chain: Some(c), .. })) = self.layer(id).map(|l| &l.kind) {
            let story = c.story;
            let last = self.all_layers().into_iter().filter_map(|l| if let LayerKind::Text(t) = &l.kind { t.chain.filter(|c| c.story == story).map(|c| (c.nr, l.id)) } else { None }).max();
            at = last.map_or(id, |l| l.1);
        }
        let mut made = 0;
        while made < most && matches!(self.layer(at).map(|l| &l.kind), Some(LayerKind::Text(t)) if t.overflows()) {
            let nr = self.pages().iter().position(|p| self.layer(p.id).is_some_and(|l| l.find(at)));
            self.start_pages(&format!("{page} 1"));
            let n = nr.unwrap_or(self.pages().len() - 1);
            let Some(p) = self.add_page(n, &format!("{page} {}", self.pages().len() + 1), false) else { break };
            let Some(r) = self.type_area(n + 1) else { break };
            let Some(new) = self.chain_more(at, r, Some(p), frame) else { break };
            at = new;
            made += 1;
            // Passt nicht einmal ein Zeichen hinein, hilft auch die nächste Seite nicht.
            if matches!(self.layer(at).map(|l| &l.kind), Some(LayerKind::Text(t)) if t.stop() == Some(0)) {
                break;
            }
        }
        made
    }
    /// Verteilt verketteten Text neu auf seine Rahmen.
    pub fn reflow(&mut self) -> bool {
        let mut all: BTreeMap<(u32, usize), Vec<(u32, LayerId, TextSpec)>> = BTreeMap::new();
        for l in self.all_layers() {
            if let LayerKind::Text(t) = &l.kind {
                if let Some(c) = t.chain {
                    // Eine kopierte Kette ist eine eigene.
                    let twin = (0..).find(|k| all.get(&(c.story, *k)).is_none_or(|v| v.iter().all(|o| o.0 != c.nr))).unwrap_or(0);
                    all.entry((c.story, twin)).or_default().push((c.nr, l.id, t.clone()));
                }
            }
        }
        let mut free = self.fresh_story();
        let mut any = false;
        for ((mut story, twin), mut v) in all {
            if twin > 0 {
                story = free;
                free += 1;
            }
            v.sort_by_key(|f| (f.0, f.1));
            let mut rest = v[0].2.clone();
            v[1..].iter().for_each(|f| rest.append(&f.2));
            let single = v.len() == 1;
            let mut cont = false;
            let count = v.len();
            for (i, (_, id, old)) in v.into_iter().enumerate() {
                let mut t = rest.clone();
                (t.matrix, t.flow, t.box_width, t.dir, t.warp, t.warp_amount) = (old.matrix, old.flow.clone(), old.box_width, old.dir, old.warp, old.warp_amount);
                t.chain = (!single).then_some(Chain { story, nr: i as u32, cont, more: false });
                rest.text.clear();
                (rest.spans, rest.pars) = (vec![], vec![]);
                if i + 1 < count {
                    if let Some(at) = t.stop() {
                        let r = t.split_off(at);
                        (rest.text, rest.spans, rest.pars) = (r.text, r.spans, r.pars);
                        cont = !(at == 0 && !cont) && !t.text.ends_with('\n');
                        if let Some(c) = &mut t.chain {
                            c.more = cont;
                        }
                    }
                }
                if t != old {
                    any = true;
                    if let Some(l) = self.layer_mut(id) {
                        l.kind = LayerKind::Text(t);
                        l.rerender();
                    }
                }
            }
        }
        any
    }
    /// Setzt Seitenzahlen in Texte mit `{n}` und `{N}`. Wer die fertige Zahl überschreibt, bekommt einen gewöhnlichen Text.
    pub fn number_pages(&mut self, old: Option<&Document>) -> bool {
        let n = self.pages().len();
        let mut any = false;
        for (i, p) in self.layers.iter_mut().filter(|l| l.board.is_some()).enumerate() {
            let name = p.name.clone();
            p.walk_mut(&mut |l| {
                let id = l.id;
                let LayerKind::Text(t) = &mut l.kind else { return };
                if t.chain.is_some() || t.auto.is_empty() && !t.text.contains('{') {
                    return;
                }
                let was = old.and_then(|o| o.layer(id)).and_then(|l| if let LayerKind::Text(t) = &l.kind { Some(t.text.as_str()) } else { None });
                if ["{n}", "{N}", "{name}"].iter().any(|k| t.text.contains(k)) {
                    t.auto = t.text.clone();
                } else if was.is_some_and(|w| w != t.text) {
                    t.auto.clear();
                }
                if t.auto.is_empty() {
                    return;
                }
                let new = t.auto.replace("{n}", &(i + 1).to_string()).replace("{N}", &n.to_string()).replace("{name}", &name);
                if new != t.text {
                    t.retype(new);
                    l.rerender();
                    any = true;
                }
            });
        }
        any
    }
    /// Setzt eine Ebene auf alle Seiten an dieselbe Stelle, bei Doppelseiten gespiegelt.
    pub fn spread_layer(&mut self, id: LayerId) -> usize {
        let pages = self.pages();
        let Some(from) = pages.iter().position(|p| self.layer(p.id).is_some_and(|l| l.find(id))) else { return 0 };
        let Some(src) = self.layer(id).cloned().filter(|l| l.board.is_none()) else { return 0 };
        let facing = self.book.is_some_and(|b| b.facing);
        let (b, r0) = (src.content_bounds(), pages[from].rect);
        let mut n = 0;
        for (i, p) in pages.iter().enumerate().filter(|p| p.0 != from) {
            let mut l = src.duplicate();
            if let LayerKind::Text(t) = &mut l.kind {
                if !t.auto.is_empty() {
                    t.retype(t.auto.clone());
                }
            }
            let mut dx = p.rect.x0 - r0.x0;
            if facing && i % 2 != from % 2 {
                dx = p.rect.x1 - (b.x1 - r0.x0) - b.x0;
            }
            l.translate(dx, p.rect.y0 - r0.y0);
            if let Some(k) = self.layer_mut(p.id).and_then(|l| l.children_mut()) {
                k.push(l);
                n += 1;
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Align;

    fn words(n: usize) -> String {
        (0..n).map(|i| if i % 40 == 39 { "Absatz.\n".to_string() } else { format!("Wort{i} ") }).collect()
    }
    fn texts(d: &Document) -> Vec<TextSpec> {
        let mut v: Vec<TextSpec> = d.all_layers().iter().filter_map(|l| if let LayerKind::Text(t) = &l.kind { Some(t.clone()) } else { None }).collect();
        v.sort_by_key(|t| t.chain.map(|c| c.nr));
        v
    }
    fn story(d: &Document) -> String {
        texts(d).iter().map(|t| t.text.as_str()).collect()
    }
    fn start(n: usize) -> (Document, LayerId) {
        let mut d = Document::new(400, 560, 72.0, None, "");
        d.start_pages("Seite 1");
        d.book = Some(Book { facing: true, bleed: 3.0, margin: [10.0; 4], ..Default::default() });
        let mut t = TextSpec { text: words(n), size: 14.0, align: Align::Justify, matrix: [1.0, 0.0, 0.0, 1.0, 28.0, 28.0], ..Default::default() };
        t.flow = Some(Flow::In { path: block([0.0, 0.0, 340.0, 500.0]), inset: 0.0 });
        let mut big = t.look();
        big.bold = true;
        t.set_range(Some((900, 1500)), &big);
        let l = Layer::text("Text", t);
        let id = l.id;
        let p = d.pages()[0].id;
        d.layer_mut(p).unwrap().children_mut().unwrap().push(l);
        (d, id)
    }
    #[test]
    fn long_text_fills_new_pages_without_loss() {
        let (mut d, id) = start(900);
        let all = story(&d);
        let n = d.fill_pages(id, 50, "Seite", "Text");
        assert!(n >= 2, "{n}");
        assert_eq!(d.pages().len(), n + 1);
        assert_eq!(story(&d), all);
        let t = texts(&d);
        assert!(!t.last().unwrap().overflows());
        let bold: usize = t.iter().flat_map(|t| t.segments()).filter(|s| s.look.bold).map(|s| s.to - s.from).sum();
        assert_eq!(bold, 600);
        // Ein Rahmen wird kleiner, der Text läuft weiter.
        let first = t[0].text.len();
        if let LayerKind::Text(t) = &mut d.layer_mut(id).unwrap().kind {
            t.flow = Some(Flow::In { path: block([0.0, 0.0, 340.0, 200.0]), inset: 0.0 });
        }
        assert!(d.reflow());
        assert!(texts(&d)[0].text.len() < first / 2);
        assert_eq!(story(&d), all);
        assert!(!d.reflow());
        // Eine gelöschte Seite nimmt keinen Text mit.
        assert!(d.delete_page(1));
        d.reflow();
        assert_eq!(story(&d), all);
        assert!(d.unchain(id));
        assert!(texts(&d).iter().all(|t| t.chain.is_none()));
    }
    #[test]
    fn copied_chains_live_on_their_own() {
        let (mut d, id) = start(500);
        d.fill_pages(id, 9, "Seite", "Text");
        let n = d.pages().len();
        for i in 0..n {
            d.add_page(d.pages().len() - 1, "Kopie", false);
            let l = d.layer(d.pages()[i].id).unwrap().children().unwrap()[0].duplicate();
            let p = d.pages().last().unwrap().id;
            d.layer_mut(p).unwrap().children_mut().unwrap().push(l);
        }
        d.reflow();
        let ids: std::collections::BTreeSet<u32> = texts(&d).iter().filter_map(|t| t.chain).map(|c| c.story).collect();
        assert_eq!(ids.len(), 2);
    }
    #[test]
    fn facing_pages_share_the_spine() {
        let mut d = Document::new(200, 300, 72.0, None, "");
        d.start_pages("1");
        d.book = Some(Book { facing: true, ..Default::default() });
        for i in 2..=5 {
            d.add_page(i - 2, &i.to_string(), false).unwrap();
        }
        let p = d.pages();
        assert_eq!(p.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["1", "2", "3", "4", "5"]);
        assert_eq!(p[1].rect.x1, p[2].rect.x0);
        assert_eq!(p[3].rect.x1, p[4].rect.x0);
        assert!(p.iter().all(|p| d.rect().intersect(&p.rect) == p.rect));
        // Der innere Rand liegt am Bund.
        d.book = Some(Book { facing: true, bleed: 0.0, margin: [10.0, 5.0, 10.0, 20.0], ..Default::default() });
        let (l, r) = (d.type_area(1).unwrap(), d.type_area(2).unwrap());
        assert!((p[1].rect.x1 as f32 - l[2] - d.mm(20.0)).abs() < 0.01 && (r[0] - p[2].rect.x0 as f32 - d.mm(20.0)).abs() < 0.01);
        assert!(d.move_page(4, 0));
        assert_eq!(d.pages()[0].name, "5");
    }
    #[test]
    fn numbers_follow_the_order() {
        let mut d = Document::new(200, 300, 72.0, None, "");
        d.start_pages("A");
        let l = Layer::text("Zahl", TextSpec { text: "{n} / {N}".into(), size: 12.0, matrix: [1.0, 0.0, 0.0, 1.0, 20.0, 280.0], ..Default::default() });
        let id = l.id;
        let p = d.pages()[0].id;
        d.layer_mut(p).unwrap().children_mut().unwrap().push(l);
        d.add_page(0, "B", false);
        d.add_page(1, "C", false);
        assert_eq!(d.spread_layer(id), 2);
        d.number_pages(None);
        let read = |d: &Document| -> Vec<String> { d.pages().iter().map(|p| if let LayerKind::Text(t) = &d.layer(p.id).unwrap().children().unwrap().last().unwrap().kind { t.text.clone() } else { String::new() }).collect() };
        assert_eq!(read(&d), ["1 / 3", "2 / 3", "3 / 3"]);
        let old = d.clone();
        d.move_page(2, 0);
        d.number_pages(Some(&old));
        assert_eq!(read(&d), ["1 / 3", "2 / 3", "3 / 3"]);
        // Von Hand geändert bleibt geändert.
        let old = d.clone();
        if let LayerKind::Text(t) = &mut d.layer_mut(id).unwrap().kind {
            t.retype("Ende".into());
        }
        d.number_pages(Some(&old));
        assert_eq!(read(&d)[1], "Ende");
    }
}
