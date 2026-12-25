//! Arbeitsschritte, die mehrere Bausteine verbinden: Kopieren, Füllen, Zusammenfügen, Ausrichten.

use crate::adjust::{Adjustment, apply_compiled, mix_selected};
use crate::blend::BlendMode;
use crate::buffer::{IRect, Mask, PixelBuf, Rgba, Tint};
use crate::compose::{Compositor, gradient_color};
use crate::document::*;
use crate::filters;
use crate::paint::paint_over;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignTo {
    Left,
    CenterH,
    Right,
    Top,
    CenterV,
    Bottom,
}

impl Document {
    /// Ersetzt die Pixel der aktiven Rasterebene, begrenzt auf die Auswahl.
    fn replace_pixels(&mut self, f: impl FnOnce(&PixelBuf) -> PixelBuf) -> bool {
        let sel = self.selection.clone();
        let Some(l) = self.active_mut().filter(|l| l.is_raster() && !l.lock_pixels && l.pixels.w > 0) else { return false };
        let mut n = f(&l.pixels);
        if let Some(s) = sel {
            n = mix_selected(&l.pixels, &n, &s, (l.x, l.y));
        }
        if l.lock_alpha {
            let old = l.pixels.clone();
            n.map_alpha(&|x, y, _| old.px(x, y)[3]);
        }
        l.pixels = Arc::new(n);
        true
    }
    pub fn adjust_active(&mut self, a: &Adjustment) -> bool {
        let c = a.compile_for(&self.color);
        self.replace_pixels(|p| apply_compiled(p, &c))
    }
    pub fn map_active(&mut self, f: impl FnOnce(&PixelBuf) -> PixelBuf) -> bool {
        self.replace_pixels(f)
    }
    /// Filter auf die aktive Ebene. Bei Smartobjekten wird er als Smartfilter angehängt.
    pub fn filter_active(&mut self, id: &str, v: &[f32], fg: Rgba, bg: Rgba) -> bool {
        let doc = self.rect();
        let sel = self.selection.is_some();
        let render = filters::find(id).is_some_and(|f| f.group == filters::Group::Render) || id == "offset";
        let Some(l) = self.active_mut() else { return false };
        if let LayerKind::Smart(s) = &mut l.kind {
            s.filters.push(SmartFilter { id: id.into(), params: v.to_vec(), fg, bg, enabled: true });
            l.rerender();
            return true;
        }
        if !l.is_raster() || l.lock_pixels {
            return false;
        }
        // Renderfilter füllen das ganze Bild, Weichzeichner brauchen Platz für ihren Rand.
        if render {
            l.ensure_covers(doc);
        } else if !sel && !l.lock_alpha {
            let b = l.content_bounds();
            if !b.is_empty() {
                l.ensure_covers(b.expand(filters::margin(id, v)).intersect(&doc.union(&l.rect())));
            }
        }
        let (fg, bg) = (self.color.tint(fg), self.color.tint(bg));
        self.replace_pixels(|p| filters::apply(id, p, v, fg, bg))
    }

    /// Ausgewählter Teil der aktiven Ebene mit Lage im Dokument.
    pub fn copy_pixels(&self) -> Option<(PixelBuf, i32, i32)> {
        let l = self.active_layer().filter(|l| l.has_pixels())?;
        cut_out(&l.pixels, (l.x, l.y), self.selection.as_deref())
    }
    pub fn copy_merged(&self, c: &Compositor) -> Option<(PixelBuf, i32, i32)> {
        cut_out(&c.flatten(self), (0, 0), self.selection.as_deref())
    }
    /// Löscht den ausgewählten Inhalt. Ohne Auswahl wird die ganze Ebene geleert.
    pub fn clear_pixels(&mut self) -> bool {
        let sel = self.selection.clone();
        let Some(l) = self.active_mut().filter(|l| l.is_raster() && !l.lock_pixels && !l.lock_alpha) else { return false };
        let (ox, oy) = (l.x, l.y);
        Arc::make_mut(&mut l.pixels).map_alpha(&|x, y, a| {
            let s = sel.as_ref().map_or(255, |s| s.get(x + ox, y + oy));
            a * (255 - s) as f32 / 255.0
        });
        true
    }
    pub fn fill_active(&mut self, color: Rgba, opacity: f32) -> bool {
        let sel = self.selection.clone();
        let c = self.color.tint(color);
        self.paint_each(&|x, y| (c, sel.as_ref().map_or(1.0, |s| s.get(x, y) as f32 / 255.0) * opacity))
    }
    /// Füllt eine Maske (Dokumentkoordinaten) mit einer Farbe, zusätzlich begrenzt auf die Auswahl.
    pub fn fill_mask(&mut self, m: &Mask, color: Rgba, opacity: f32) -> bool {
        let sel = self.selection.clone();
        let c = self.color.tint(color);
        self.paint_each(&|x, y| {
            let s = sel.as_ref().map_or(1.0, |s| s.get(x, y) as f32 / 255.0);
            (c, m.get(x, y) as f32 / 255.0 * opacity * s)
        })
    }
    pub fn gradient_active(&mut self, g: &GradientSpec, a: [f32; 2], b: [f32; 2], opacity: f32) -> bool {
        let sel = self.selection.clone();
        let (main, black) = if self.color.translates() {
            let (c, k) = self.color.split_stops(&g.stops);
            (GradientSpec { stops: c, ..g.clone() }, self.color.is_cmyk().then(|| GradientSpec { stops: k, ..g.clone() }))
        } else {
            (g.clone(), None)
        };
        self.paint_each(&|x, y| {
            let s = sel.as_ref().map_or(1.0, |s| s.get(x, y) as f32 / 255.0);
            let at = |g: &GradientSpec| gradient_color(g, [x as f32 + 0.5, y as f32 + 0.5], a, b).map(|v| v * 255.0);
            (Tint { px: at(&main), k: black.as_ref().map_or(255.0, |k| at(k)[0]) }, if s <= 0.0 { 0.0 } else { opacity * s })
        })
    }
    /// Malt auf jede Stelle des Dokuments; `f` nennt Farbe und Deckung.
    fn paint_each(&mut self, f: &(dyn Fn(i32, i32) -> (Tint, f32) + Sync)) -> bool {
        use rayon::prelude::*;
        let r = self.rect();
        let Some(l) = self.active_mut().filter(|l| l.is_raster() && !l.lock_pixels) else { return false };
        if !l.lock_alpha {
            l.ensure_covers(r);
        }
        let (ox, oy, w, la) = (l.x, l.y, l.pixels.w as usize, l.lock_alpha);
        if w == 0 {
            return false;
        }
        Arc::make_mut(&mut l.pixels).planes().par_iter_mut().enumerate().for_each(|(y, (row, black))| {
            for x in 0..w {
                let (dx, dy) = (x as i32 + ox, y as i32 + oy);
                if r.contains(dx, dy) {
                    let (c, a) = f(dx, dy);
                    row.put(x, paint_over(row.px(x), c.px, a, la));
                    if let Some(b) = black {
                        b.put(x, paint_over(b.px(x), c.black(), a, la));
                    }
                }
            }
        });
        true
    }

    /// Neue Ebene durch Kopie oder Ausschneiden (Strg+J, Strg+Umschalt+J).
    pub fn layer_via(&mut self, cut: bool, name: &str) -> bool {
        if self.selection.is_none() {
            let Some(mut l) = self.active_layer().map(Layer::duplicate) else { return false };
            if !cut {
                l.name = name.into();
                self.insert_above_active(l);
                return true;
            }
            return false;
        }
        let Some((p, x, y)) = self.copy_pixels() else { return false };
        if cut && !self.clear_pixels() {
            return false;
        }
        self.insert_above_active(Layer::raster(name, p, x, y));
        self.selection = None;
        true
    }

    /// Auswahl in Koordinaten der aktiven Ebene, dazu deren bearbeitbare Pixel.
    fn picked(&self) -> Option<(Mask, Arc<PixelBuf>)> {
        let l = self.active_layer().filter(|l| l.is_raster() && !l.lock_pixels && l.pixels.w > 0)?;
        let m = self.selection.as_ref()?.crop(l.rect(), 0);
        (!m.is_blank()).then(|| (m, l.pixels.clone()))
    }
    /// Ausbessern: überträgt Struktur von einer Stelle auf eine andere und passt die Farben an.
    /// `to_target`: Die Auswahl ist die gute Stelle und wird auf den Fehler gezogen, sonst umgekehrt.
    pub fn patch_active(&mut self, dx: i32, dy: i32, to_target: bool) -> bool {
        let Some((m, p)) = self.picked() else { return false };
        let n = if to_target { crate::paint::heal(&p, &p, &shifted(&m, dx, dy), (-dx, -dy)) } else { crate::paint::heal(&p, &p, &m, (dx, dy)) };
        self.put_pixels(n);
        self.shift_selection(dx, dy);
        true
    }
    /// Inhaltsbasiertes Verschieben: Der Ausschnitt wandert, die Lücke wird passend gefüllt. Mit `extend` bleibt er auch am alten Ort.
    pub fn content_move(&mut self, dx: i32, dy: i32, extend: bool) -> bool {
        let Some((m, p)) = self.picked() else { return false };
        // Etwas Rand mitnehmen, sonst bleibt der Umriss des Gegenstands stehen.
        let hole = if extend { None } else { Some(crate::paint::content_aware(&p, &crate::selection::grow(&m, 3.0))) };
        let base = hole.as_ref().unwrap_or(&p);
        let n = crate::paint::heal(base, &p, &shifted(&m, dx, dy), (-dx, -dy));
        self.put_pixels(n);
        self.shift_selection(dx, dy);
        true
    }
    fn put_pixels(&mut self, n: PixelBuf) {
        if let Some(l) = self.active_mut() {
            l.pixels = Arc::new(n);
        }
    }
    fn shift_selection(&mut self, dx: i32, dy: i32) {
        self.selection = self.selection.as_ref().map(|s| Arc::new(shifted(s, dx, dy))).filter(|s| !s.is_blank());
    }

    /// Alle gemeinsam bewegten Ebenen: die markierten und was mit ihnen verknüpft ist.
    pub fn moving(&self) -> Vec<LayerId> {
        let mut ids = self.selected_roots();
        let links: Vec<u32> = ids.iter().filter_map(|i| self.layer(*i)).map(|l| l.link).filter(|l| *l > 0).collect();
        if links.is_empty() {
            return ids;
        }
        fn add(l: &Layer, links: &[u32], ids: &mut Vec<LayerId>) {
            if ids.contains(&l.id) {
                return;
            }
            if links.contains(&l.link) {
                ids.push(l.id);
                return;
            }
            l.children().into_iter().flatten().for_each(|c| add(c, links, ids));
        }
        self.layers.iter().for_each(|l| add(l, &links, &mut ids));
        // Liegt eine verknüpfte Gruppe über einer markierten Ebene, bewegt die Gruppe sie schon mit.
        let inner = |id: LayerId| ids.iter().any(|o| *o != id && self.layer(*o).is_some_and(|l| l.children().is_some_and(|c| c.iter().any(|c| c.find(id)))));
        
        ids.iter().copied().filter(|i| !inner(*i)).collect()
    }
    /// Verknüpft die markierten Ebenen oder löst sie, wenn sie schon alle zusammengehören.
    pub fn toggle_link(&mut self) -> bool {
        let ids = self.selected_roots();
        let links: Vec<u32> = ids.iter().filter_map(|i| self.layer(*i)).map(|l| l.link).collect();
        let joined = links.first().is_some_and(|f| *f > 0 && links.iter().all(|l| l == f));
        if !joined && ids.len() < 2 {
            return false;
        }
        let n = if joined { 0 } else { self.all_layers().iter().map(|l| l.link).max().unwrap_or(0) + 1 };
        for i in ids {
            if let Some(l) = self.layer_mut(i) {
                l.link = n;
            }
        }
        // Eine einzelne übrig gebliebene Ebene ist mit nichts mehr verknüpft.
        let all: Vec<u32> = self.all_layers().iter().map(|l| l.link).collect();
        for l in &mut self.layers {
            l.walk_mut(&mut |l| if all.iter().filter(|a| **a == l.link).count() < 2 { l.link = 0 });
        }
        true
    }

    /// Neue Zeichenfläche. Reicht sie über das Bild hinaus, wächst die Arbeitsfläche mit.
    pub fn add_board(&mut self, name: &str, r: IRect, color: Option<Rgba>) -> bool {
        let u = self.rect().union(&r);
        if r.is_empty() || !size_ok(u.w() as u32, u.h() as u32) {
            return false;
        }
        if u != self.rect() {
            self.set_canvas(u, false);
        }
        let r = r.translate(-u.x0, -u.y0);
        // Liegt schon alles auf dieser Fläche, gehört es darauf.
        let first = !self.layers.iter().any(|l| l.board.is_some());
        let mut kids = vec![];
        if first && self.layers.iter().all(|l| !l.is_group() && l.has_pixels() && l.rect().intersect(&r) == l.rect()) {
            kids = std::mem::take(&mut self.layers);
        }
        let mut l = Layer::group(name, kids);
        l.board = Some(Board { rect: r, color });
        let id = l.id;
        self.layers.push(l);
        self.select_layer(id);
        true
    }
    /// Legt die Arbeitsfläche eng um alle Zeichenflächen.
    pub fn fit_boards(&mut self) {
        let u = self.layers.iter().filter_map(|l| l.board).fold(IRect::EMPTY, |u, b| if u.is_empty() { b.rect } else { u.union(&b.rect) });
        if !u.is_empty() && u != self.rect() && size_ok(u.w() as u32, u.h() as u32) {
            self.set_canvas(u, false);
        }
    }

    /// Rendert Ebenen zu einer Rasterebene.
    fn bake(&self, c: &Compositor, layers: &[Layer], name: &str) -> Layer {
        let r = layers.iter().fold(self.rect(), |r, l| r.union(&l.rect().intersect(&self.rect().expand(4000))));
        let p = c.render_layers(self, layers, r);
        let mut l = Layer::raster(name, p, r.x0, r.y0);
        l.trim();
        l
    }
    /// Fügt markierte Ebenen zusammen, bei einer einzelnen mit der darunter.
    pub fn merge(&mut self, c: &Compositor) -> bool {
        let mut ids = self.selected_roots();
        if ids.len() == 1 {
            let Some(l) = self.layer(ids[0]) else { return false };
            if !l.is_group() {
                let Some(p) = self.path_of(ids[0]) else { return false };
                let Some((i, parents)) = p.split_last() else { return false };
                if *i == 0 {
                    return false;
                }
                let Some(s) = self.siblings_mut(parents) else { return false };
                ids.insert(0, s[i - 1].id);
            }
        }
        let Some(base) = ids.first().and_then(|i| self.layer(*i)) else { return false };
        // Die unterste Ebene behält ihren Mischmodus und ihre Deckkraft.
        let (name, blend, opacity) = (base.name.clone(), base.blend, base.opacity);
        let solo = ids.len() == 1;
        let mut set: Vec<Layer> = ids.iter().filter_map(|i| self.layer(*i).cloned()).collect();
        if !solo {
            set[0].blend = if set[0].is_group() { BlendMode::PassThrough } else { BlendMode::Normal };
            set[0].opacity = 1.0;
            set[0].visible = true;
        }
        let clip = set[0].clip;
        set[0].clip = false;
        let mut l = self.bake(c, &set, &name);
        if !solo && blend != BlendMode::PassThrough {
            l.blend = blend;
            l.opacity = opacity;
        }
        l.clip = clip;
        let id = l.id;
        self.active = ids[ids.len() - 1];
        self.insert_above_active(l);
        for i in ids {
            self.remove_layer(i);
        }
        self.select_layer(id);
        true
    }
    pub fn merge_visible(&mut self, c: &Compositor, name: &str) {
        let l = self.bake(c, &self.layers, name);
        let id = l.id;
        let at = self.layers.iter().position(|l| l.visible).unwrap_or(0);
        self.layers.retain(|l| !l.visible);
        self.layers.insert(at.min(self.layers.len()), l);
        self.select_layer(id);
    }
    /// Reduziert auf eine Hintergrundebene, transparente Stellen werden weiß.
    pub fn flatten(&mut self, c: &Compositor, name: &str) {
        let mut p = c.flatten(self);
        on_matte(&mut p, [255; 4].into());
        let l = Layer::raster(name, p, 0, 0);
        let id = l.id;
        self.layers = vec![l];
        self.select_layer(id);
    }
    /// Neue Ebene mit dem sichtbaren Gesamtbild (Strg+Alt+Umschalt+E).
    pub fn stamp_visible(&mut self, c: &Compositor, name: &str) {
        let l = Layer::raster(name, c.flatten(self), 0, 0);
        self.insert_above_active(l);
    }

    pub fn mask_from_selection(&mut self, reveal: bool) -> bool {
        let (w, h) = (self.width, self.height);
        let sel = self.selection.take();
        let Some(l) = self.active_mut() else { return false };
        let mut m = match &sel {
            Some(s) => (**s).clone(),
            None => Mask::new(w, h, 255),
        };
        let mut outside = if sel.is_some() { 0 } else { 255 };
        if !reveal {
            m.invert();
            outside = 255 - outside;
        }
        let mut lm = LayerMask::new(m);
        lm.outside = outside;
        l.mask = Some(lm);
        true
    }
    /// Verrechnet die Maske mit den Pixeln und entfernt sie.
    pub fn apply_mask(&mut self) -> bool {
        let Some(l) = self.active_mut() else { return false };
        if l.is_group() || matches!(l.kind, LayerKind::Adjustment(_) | LayerKind::Fill(_)) {
            return false;
        }
        if l.mask.is_none() && l.vector.is_none() {
            return false;
        }
        l.rasterize();
        let (ox, oy) = (l.x, l.y);
        let mut p = l.pixels.clone();
        // Hier zählen auch gerade abgeschaltete Masken nicht: Es bleibt, was zu sehen ist.
        let veil = l.veil();
        Arc::make_mut(&mut p).map_alpha(&|x, y, a| a * veil.at(x + ox, y + oy));
        l.pixels = p;
        (l.mask, l.vector) = (None, None);
        true
    }
    /// Mehrere markierte Ebenen kommen gemeinsam in ein Smartobjekt und bleiben darin bearbeitbar.
    pub fn to_smart(&mut self, c: &Compositor) -> bool {
        if self.selected_roots().len() > 1 {
            let name = self.active_layer().map(|l| l.name.clone()).unwrap_or_default();
            if self.group_selected(&name).is_none() {
                return false;
            }
        }
        let Some(l) = self.active_layer().cloned() else { return false };
        if matches!(l.kind, LayerKind::Smart(_) | LayerKind::Adjustment(_)) {
            return false;
        }
        let mut src = l.clone();
        (src.opacity, src.fill, src.visible, src.clip) = (1.0, 1.0, true, false);
        src.blend = if l.is_group() { BlendMode::PassThrough } else { BlendMode::Normal };
        // Maske und Stil bleiben an der Ebene und damit bearbeitbar.
        if !l.is_group() {
            src.mask = None;
            src.vector = None;
            src.style = None;
        }
        let b = self.bake(c, std::slice::from_ref(&src), "");
        if b.pixels.w == 0 {
            return false;
        }
        let inner = (!l.is_raster()).then(|| {
            src.translate(-b.x, -b.y);
            let plain = src.is_group() && src.mask.is_none() && src.vector.is_none() && src.style.is_none() && src.board.is_none();
            let kids = if plain { src.children_mut().map(std::mem::take).unwrap_or_default() } else { vec![src] };
            let mut d = Document::from_layers(b.pixels.w, b.pixels.h, self.dpi, kids);
            d.color = self.color.clone();
            d.depth = self.depth;
            Arc::new(d)
        });
        let quad = crate::transform::rect_quad(b.rect());
        let Some(t) = self.active_mut() else { return false };
        if t.is_group() {
            t.mask = None;
            t.vector = None;
            t.board = None;
            t.frame = false;
            t.style = None;
        }
        if t.blend == BlendMode::PassThrough {
            t.blend = BlendMode::Normal;
        }
        t.kind = LayerKind::Smart(SmartObject { inner, ..SmartObject::new(b.pixels.clone(), quad) });
        t.rerender();
        true
    }

    /// Richtet markierte Ebenen aus: aneinander, eine einzelne an der Auswahl oder am Dokument.
    pub fn align(&mut self, to: AlignTo) -> bool {
        let ids = self.selected_roots();
        let bounds: Vec<_> = ids.iter().map(|i| (*i, self.layer(*i).map_or(IRect::EMPTY, Layer::content_bounds))).filter(|b| !b.1.is_empty()).collect();
        let area = if self.selection.is_some() || bounds.len() < 2 {
            self.selection_bounds()
        } else {
            bounds.iter().fold(IRect::EMPTY, |r, b| r.union(&b.1))
        };
        for (id, b) in &bounds {
            let (dx, dy) = match to {
                AlignTo::Left => (area.x0 - b.x0, 0),
                AlignTo::Right => (area.x1 - b.x1, 0),
                AlignTo::CenterH => ((area.x0 + area.x1 - b.x0 - b.x1) / 2, 0),
                AlignTo::Top => (0, area.y0 - b.y0),
                AlignTo::Bottom => (0, area.y1 - b.y1),
                AlignTo::CenterV => (0, (area.y0 + area.y1 - b.y0 - b.y1) / 2),
            };
            if let Some(l) = self.layer_mut(*id).filter(|l| !l.lock_position) {
                l.translate(dx, dy);
            }
        }
        !bounds.is_empty()
    }
    /// Verteilt die Mittelpunkte gleichmäßig.
    pub fn distribute(&mut self, horizontal: bool) -> bool {
        let mid = |b: IRect| if horizontal { (b.x0 + b.x1) / 2 } else { (b.y0 + b.y1) / 2 };
        let mut v: Vec<_> = self.selected_roots().iter().filter_map(|i| self.layer(*i).map(|l| (*i, mid(l.content_bounds())))).collect();
        if v.len() < 3 {
            return false;
        }
        v.sort_by_key(|b| b.1);
        let (a, n) = (v[0].1, v.len() as i32 - 1);
        let span = v[v.len() - 1].1 - a;
        for (i, (id, m)) in v.iter().enumerate() {
            let d = a + span * i as i32 / n - m;
            if let Some(l) = self.layer_mut(*id) {
                if horizontal { l.translate(d, 0) } else { l.translate(0, d) }
            }
        }
        true
    }
}

fn cut_out(p: &PixelBuf, off: (i32, i32), sel: Option<&Mask>) -> Option<(PixelBuf, i32, i32)> {
    let full = p.rect().translate(off.0, off.1);
    let r = sel.map_or(full, |s| s.bounds().intersect(&full));
    if r.is_empty() {
        return None;
    }
    let mut o = p.crop(r.translate(-off.0, -off.1));
    if let Some(s) = sel {
        o.map_alpha(&|x, y, a| a * s.get(x + r.x0, y + r.y0) as f32 / 255.0);
    }
    (!o.content_bounds().is_empty()).then_some((o, r.x0, r.y0))
}

fn shifted(m: &Mask, dx: i32, dy: i32) -> Mask {
    m.crop(m.rect().translate(-dx, -dy), 0)
}
/// Legt eine deckende Farbe unter das Bild.
pub fn on_matte(p: &mut PixelBuf, c: Tint) {
    use rayon::prelude::*;
    let under = |v: [f32; 4]| [v[0], v[1], v[2], 255.0];
    p.planes().par_iter_mut().for_each(|(row, black)| {
        for x in 0..row.len() {
            row.put(x, paint_over(under(c.px), row.px(x), 1.0, false));
            if let Some(b) = black {
                b.put(x, paint_over(under(c.black()), b.px(x), 1.0, false));
            }
        }
    });
}
