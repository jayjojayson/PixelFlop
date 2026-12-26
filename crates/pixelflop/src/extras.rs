//! Werkzeuge mit eigenen Dingen im Bild: Zeichenflächen, Slices, Notizen, Zählpunkte,
//! perspektivisches Freistellen, dazu Objektauswahl, Ausbessern und die Mustersammlung.

use crate::app::App;
use crate::canvas::{Act, Map, P, dist, drag_rect};
use crate::files::stem;
use crate::lang::{de, msg, t};
use crate::library::{join, write_pattern};
use crate::settings::dirs;
use crate::theme::{semibold, tk};
use crate::tools::Tool;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::buffer::{IRect, Mask, PixelBuf};
use pixelflop_core::color::{self, Proof};
use pixelflop_core::document::{Document, Layer, LayerId, Remark, Slice, Tally, size_ok};
use pixelflop_core::io::{self, flat, presets::split};
use pixelflop_core::paint::{self, Brush, Stroke as Brushing};
use pixelflop_core::selection::Combine;
use pixelflop_core::tile::{self, Tile};
use pixelflop_core::{segment, transform};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Zustand dieser Werkzeuge.
#[derive(Default)]
pub struct Extras {
    /// Ecken beim perspektivischen Freistellen.
    pub persp: Option<[P; 4]>,
    pub slice: Option<usize>,
    pub note: Option<usize>,
    pub tally: usize,
    /// Eigene Muster, gelesen beim ersten Bedarf.
    own: Option<Vec<(String, Arc<PixelBuf>, PathBuf)>>,
    pub tex: HashMap<String, TextureHandle>,
    pat: HashMap<String, TextureHandle>,
    pub fresh_patterns: bool,
}

/// Marke im Bild, die sich ziehen lässt.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pin {
    Note,
    Count,
    Sampler,
}

/// Rechteck im Bild, das sich an Griffen ziehen lässt.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Area {
    Board(LayerId),
    Slice(usize),
}

pub const TALLY_COLORS: [[u8; 3]; 6] = [[0x22, 0xd3, 0xee], [0xf0, 0x50, 0x9a], [0xfb, 0xbf, 0x24], [0x3e, 0xcf, 0x8e], [0xa8, 0x55, 0xf7], [0xff, 0x6b, 0x4a]];
pub const NOTE_COLOR: [u8; 3] = [0xfd, 0xe0, 0x47];

fn pattern_dir() -> Option<PathBuf> {
    Some(dirs()?.data.join("patterns"))
}

/// Griffe im Uhrzeigersinn ab links oben, 8 innen, 9 außen.
pub fn handle_at([x0, y0, x1, y1]: [f32; 4], pos: Pos2, map: Map) -> usize {
    let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let pts = [[x0, y0], [mx, y0], [x1, y0], [x1, my], [x1, y1], [mx, y1], [x0, y1], [x0, my]];
    if let Some(i) = pts.iter().position(|q| map.scr(*q).distance(pos) < 11.0) {
        return i;
    }
    let q = map.doc(pos);
    if q[0] > x0 && q[0] < x1 && q[1] > y0 && q[1] < y1 { 8 } else { 9 }
}
pub fn handle_cursor(h: usize) -> CursorIcon {
    match h {
        0 | 4 => CursorIcon::ResizeNwSe,
        2 | 6 => CursorIcon::ResizeNeSw,
        1 | 5 => CursorIcon::ResizeVertical,
        3 | 7 => CursorIcon::ResizeHorizontal,
        8 => CursorIcon::Move,
        _ => CursorIcon::Crosshair,
    }
}
fn floats(r: IRect) -> [f32; 4] {
    [r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32]
}
fn whole(r: [f32; 4]) -> IRect {
    IRect::new(r[0].round() as i32, r[1].round() as i32, r[2].round() as i32, r[3].round() as i32)
}
fn pulled(r: IRect, h: usize, dx: i32, dy: i32) -> IRect {
    let mut r = r;
    match h {
        8 => return r.translate(dx, dy),
        0 | 6 | 7 => r.x0 = (r.x0 + dx).min(r.x1 - 1),
        2..=4 => r.x1 = (r.x1 + dx).max(r.x0 + 1),
        _ => {}
    }
    match h {
        0..=2 => r.y0 = (r.y0 + dy).min(r.y1 - 1),
        4..=6 => r.y1 = (r.y1 + dy).max(r.y0 + 1),
        _ => {}
    }
    r
}
/// Größe des entzerrten Bildes: Mittel der gegenüberliegenden Seiten.
fn quad_size(q: &[P; 4]) -> [f32; 2] {
    [(dist(q[0], q[1]) + dist(q[3], q[2])) / 2.0, (dist(q[0], q[3]) + dist(q[1], q[2])) / 2.0]
}
fn convex(q: &[P; 4]) -> bool {
    (0..4).all(|i| {
        let (a, b, c) = (q[i], q[(i + 1) % 4], q[(i + 2) % 4]);
        (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]) > 1.0
    })
}

impl App {
    /// Zeichenfläche, auf der die aktive Ebene liegt.
    pub fn active_board(&self) -> Option<&Layer> {
        let d = &self.d()?.doc;
        d.layers.iter().find(|l| l.board.is_some() && l.find(d.active))
    }
    fn area_rect(&self, a: Area) -> Option<IRect> {
        let d = &self.d()?.doc;
        match a {
            Area::Board(id) => d.layer(id)?.board.map(|b| b.rect),
            Area::Slice(i) => d.slices.get(i).map(|s| s.rect),
        }
    }

    pub fn area_cursor(&self, pos: Pos2, map: Map) -> CursorIcon {
        let cur = if self.tool == Tool::Slice { self.x.slice.map(Area::Slice) } else { self.active_board().map(|l| Area::Board(l.id)) };
        handle_cursor(cur.and_then(|a| self.area_rect(a)).map_or(9, |r| handle_at(floats(r), pos, map)))
    }

    /// Mausklick für die Werkzeuge dieses Bausteins. `false`, wenn ein anderes zuständig ist.
    pub fn extra_press(&mut self, p: P, pos: Pos2, m: Modifiers, map: Map, dbl: bool) -> bool {
        let in_sel = self.d().and_then(|d| d.doc.selection.clone()).filter(|s| s.get(p[0].floor() as i32, p[1].floor() as i32) > 127);
        match self.tool {
            Tool::ObjectSelect if !self.opt.object_lasso => self.act = Act::Marquee { from: p, to: p, mode: self.mode(m), held: Modifiers::NONE },
            Tool::ObjectSelect => self.act = Act::Lasso { pts: vec![p], mode: self.mode(m), magnet: None },
            Tool::Patch | Tool::ContentMove => {
                self.act = match in_sel {
                    Some(base) if !m.shift && !m.alt => Act::PatchDrag { from: p, base },
                    _ => Act::Lasso { pts: vec![p], mode: self.mode(m), magnet: None },
                };
            }
            Tool::PerspCrop => {
                if dbl {
                    self.commit_persp();
                    return true;
                }
                let Some(q) = self.x.persp else {
                    self.act = Act::PerspNew { from: p };
                    return true;
                };
                let hit = q.iter().position(|c| map.scr(*c).distance(pos) < 12.0);
                self.act = Act::Persp { corner: hit, from: p, quad: q };
            }
            Tool::Artboard | Tool::Slice => {
                let slice = self.tool == Tool::Slice;
                let Some(d) = self.d() else { return true };
                let cur = if slice { self.x.slice.map(Area::Slice) } else { self.active_board().map(|l| Area::Board(l.id)) };
                let h = |r: IRect| handle_at(floats(r), pos, map);
                // Erst die Griffe des gewählten Rechtecks, dann das oberste unter der Maus.
                let mut hit = cur.and_then(|a| self.area_rect(a).map(|r| (a, h(r)))).filter(|x| x.1 < 9);
                if hit.is_none() {
                    let (x, y) = (p[0].floor() as i32, p[1].floor() as i32);
                    hit = if slice {
                        d.doc.slices.iter().rposition(|s| s.rect.contains(x, y)).map(|i| (Area::Slice(i), 8))
                    } else {
                        d.doc.layers.iter().rev().find(|l| l.board.is_some_and(|b| b.rect.contains(x, y))).map(|l| (Area::Board(l.id), 8))
                    };
                }
                match hit.and_then(|(a, h)| self.area_rect(a).map(|r| (a, h, r))) {
                    Some((what, h, rect)) => {
                        match what {
                            Area::Slice(i) => self.x.slice = Some(i),
                            Area::Board(id) => {
                                if self.active_board().is_none_or(|l| l.id != id) {
                                    if let Some(d) = self.dm() {
                                        d.select_layer(id);
                                    }
                                }
                            }
                        }
                        let Some(orig) = self.d().map(|d| Box::new(d.doc.clone())) else { return true };
                        self.act = Act::AreaDrag { what, h, from: p, rect, orig };
                    }
                    None => self.act = Act::AreaNew { from: p, to: p },
                }
            }
            Tool::Note => {
                let hit = self.d().and_then(|d| d.doc.notes.iter().rposition(|n| map.scr(n.at).distance(pos) < 14.0));
                match hit {
                    Some(i) => {
                        self.x.note = Some(i);
                        self.act = Act::PinDrag { i, from: p, what: Pin::Note };
                    }
                    None => {
                        self.edit(t("Notiz", "Note"), |d, _| {
                            d.notes.push(Remark { at: p, text: String::new(), color: NOTE_COLOR });
                            true
                        });
                        self.x.note = self.d().and_then(|d| d.doc.notes.len().checked_sub(1));
                    }
                }
            }
            Tool::Sampler => {
                let hit = self.d().and_then(|d| d.doc.samplers.iter().rposition(|q| map.scr(*q).distance(pos) < 11.0));
                match hit {
                    Some(i) if m.alt => {
                        self.edit(t("Farbaufnehmer entfernen", "Remove Color Sampler"), |d, _| {
                            d.samplers.remove(i);
                            true
                        });
                    }
                    Some(i) => self.act = Act::PinDrag { i, from: p, what: Pin::Sampler },
                    None if m.alt => {}
                    None => {
                        if self.d().is_some_and(|d| d.doc.samplers.len() >= 10) {
                            self.toast(t("Mehr als zehn Farbaufnehmer gehen nicht.", "No more than ten color samplers."));
                            return true;
                        }
                        self.edit(Tool::Sampler.name(), |d, _| {
                            d.samplers.push(p);
                            true
                        });
                        self.show_pane(crate::dock::Pane::Info);
                    }
                }
            }
            Tool::Count => {
                let k = self.x.tally;
                let hit = self.d().and_then(|d| d.doc.tallies.get(k)).and_then(|c| c.points.iter().rposition(|q| map.scr(*q).distance(pos) < 10.0));
                if m.alt {
                    if let Some(i) = hit {
                        self.edit(t("Zählpunkt entfernen", "Remove Count Point"), |d, _| {
                            d.tallies[k].points.remove(i);
                            true
                        });
                    }
                    return true;
                }
                if let Some(i) = hit {
                    self.act = Act::PinDrag { i, from: p, what: Pin::Count };
                    return true;
                }
                self.edit(t("Zählen", "Count"), |d, _| {
                    if d.tallies.is_empty() {
                        d.tallies.push(new_tally(0));
                    }
                    let k = k.min(d.tallies.len() - 1);
                    d.tallies[k].points.push(p);
                    true
                });
                self.x.tally = k.min(self.d().map_or(0, |d| d.doc.tallies.len().saturating_sub(1)));
            }
            _ => return false,
        }
        true
    }

    pub fn extra_drag(&mut self, p: P, m: Modifiers) {
        match &mut self.act {
            Act::PatchDrag { from, base } => {
                let (dx, dy) = ((p[0] - from[0]).round() as i32, (p[1] - from[1]).round() as i32);
                let b = base.clone();
                if let Some(d) = self.dm() {
                    d.doc.selection = Some(b);
                    Self::shift_selection(&mut d.doc, dx, dy);
                }
            }
            Act::PerspNew { from } => {
                let r = drag_rect(*from, p, None, false);
                self.x.persp = Some([[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]]);
            }
            Act::Persp { corner, from, quad } => {
                let mut q = *quad;
                let d = [p[0] - from[0], p[1] - from[1]];
                match corner {
                    Some(i) => q[*i] = [q[*i][0] + d[0], q[*i][1] + d[1]],
                    None => q = q.map(|c| [c[0] + d[0], c[1] + d[1]]),
                }
                if convex(&q) {
                    self.x.persp = Some(q);
                }
            }
            Act::AreaNew { to, .. } => *to = p,
            Act::AreaDrag { what, h, from, rect, orig } => {
                let (mut dx, mut dy) = ((p[0] - from[0]).round() as i32, (p[1] - from[1]).round() as i32);
                if m.shift && *h == 8 {
                    if dx.abs() > dy.abs() { dy = 0 } else { dx = 0 }
                }
                let (what, r, mut doc) = (*what, pulled(*rect, *h, dx, dy), (**orig).clone());
                let inner = *h == 8;
                match what {
                    Area::Slice(i) => {
                        if let Some(s) = doc.slices.get_mut(i) {
                            s.rect = r;
                        }
                    }
                    Area::Board(id) => {
                        if let Some(l) = doc.layer_mut(id) {
                            if inner {
                                l.translate(dx, dy);
                            } else if let Some(b) = &mut l.board {
                                b.rect = r;
                            }
                        }
                    }
                }
                if let Some(d) = self.dm() {
                    d.doc = doc;
                    if matches!(what, Area::Board(_)) {
                        d.touch_all();
                    }
                }
            }
            Act::PinDrag { i, what, .. } => {
                let (i, what, k) = (*i, *what, self.x.tally);
                if let Some(d) = self.dm() {
                    let at = match what {
                        Pin::Count => d.doc.tallies.get_mut(k).and_then(|c| c.points.get_mut(i)),
                        Pin::Note => d.doc.notes.get_mut(i).map(|n| &mut n.at),
                        Pin::Sampler => d.doc.samplers.get_mut(i),
                    };
                    if let Some(a) = at {
                        *a = p;
                    }
                }
            }
            _ => {}
        }
    }

    pub fn extra_release(&mut self, act: Act, p: P, m: Modifiers, map: Map) {
        match act {
            Act::PatchDrag { from, base } => {
                let (dx, dy) = ((p[0] - from[0]).round() as i32, (p[1] - from[1]).round() as i32);
                if let Some(d) = self.dm() {
                    d.doc.selection = Some(base);
                }
                if (dx, dy) == (0, 0) {
                    return;
                }
                let (patch, to, ext) = (self.tool == Tool::Patch, self.opt.patch_target, self.opt.move_extend);
                self.edit_pixels(self.tool.name(), |d, _| if patch { d.patch_active(dx, dy, to) } else { d.content_move(dx, dy, ext) });
            }
            Act::PerspNew { .. } => {
                if self.x.persp.is_some_and(|q| quad_size(&q).iter().any(|v| *v * map.s < 8.0)) {
                    self.x.persp = None;
                }
            }
            Act::AreaNew { from, to } => {
                let r = whole(drag_rect(from, to, m.shift.then_some(1.0), false));
                if (r.w().min(r.h()) as f32) * map.s < 6.0 {
                    self.x.slice = None;
                    return;
                }
                if self.tool == Tool::Slice {
                    self.add_slices(vec![r]);
                } else {
                    self.add_board(r);
                }
            }
            Act::AreaDrag { what, h, rect, orig, .. } => {
                let Some(d) = self.docs.get_mut(self.cur) else { return };
                if d.doc == *orig {
                    return;
                }
                let _ = rect;
                if let Area::Board(_) = what {
                    let old = d.doc.rect();
                    let u = d.doc.layers.iter().filter_map(|l| l.board).fold(old, |u, b| u.union(&b.rect));
                    if u != old && size_ok(u.w() as u32, u.h() as u32) {
                        d.doc.set_canvas(u, false);
                    }
                }
                d.commit(match (what, h) {
                    (Area::Board(_), 8) => t("Zeichenfläche verschieben", "Move Artboard"),
                    (Area::Board(_), _) => t("Zeichenfläche ändern", "Resize Artboard"),
                    _ => t("Slice ändern", "Change Slice"),
                });
                d.touch_all();
            }
            Act::PinDrag { from, what, .. } => {
                if dist(from, p) * map.s < 2.0 {
                    if let Some(d) = self.dm() {
                        d.doc = d.hist.now().clone();
                    }
                } else if let Some(d) = self.dm() {
                    d.commit(match what {
                        Pin::Count => t("Zählpunkt verschieben", "Move Count Point"),
                        Pin::Note => t("Notiz verschieben", "Move Note"),
                        Pin::Sampler => t("Farbaufnehmer verschieben", "Move Color Sampler"),
                    });
                }
            }
            _ => {}
        }
    }

    /// Tasten für diese Werkzeuge.
    pub fn extra_key(&mut self, key: Key) -> bool {
        let del = matches!(key, Key::Delete | Key::Backspace);
        match (self.tool, key) {
            (Tool::PerspCrop, Key::Enter) if self.x.persp.is_some() => self.commit_persp(),
            (Tool::PerspCrop, Key::Escape) if self.x.persp.is_some() => self.x.persp = None,
            (Tool::Slice, _) if del && self.x.slice.is_some() => self.delete_slice(),
            (Tool::Note, _) if del && self.x.note.is_some() => self.delete_note(),
            (Tool::Note, Key::Escape) if self.x.note.is_some() => self.x.note = None,
            _ => return false,
        }
        true
    }

    // ---- Objektauswahl ----

    pub fn select_object(&mut self, hint: Mask, mode: Combine) {
        let Some(img) = self.sample_image(self.opt.all_layers) else { return };
        let m = segment::object(&img, &hint);
        if m.is_blank() {
            self.toast(t("Hier war kein Gegenstand zu erkennen.", "No object was found here."));
            return;
        }
        self.select(Tool::ObjectSelect.name(), m, mode);
    }

    // ---- Perspektivisch freistellen ----

    pub fn commit_persp(&mut self) {
        let Some(q) = self.x.persp.take() else { return };
        let auto = quad_size(&q);
        let s: Vec<u32> = (0..2).map(|i| if self.opt.persp_size[i] >= 1.0 { self.opt.persp_size[i] } else { auto[i] }.round().max(1.0) as u32).collect();
        if !size_ok(s[0], s[1]) {
            return;
        }
        if self.edit(Tool::PerspCrop.name(), |d, _| d.crop_quad(&q, s[0], s[1])) {
            self.refit(true);
        }
    }

    // ---- Zeichenflächen und Slices ----

    pub fn add_board(&mut self, r: IRect) {
        let n = self.d().map_or(0, |d| d.doc.layers.iter().filter(|l| l.board.is_some()).count()) + 1;
        let name = format!("{} {n}", t("Zeichenfläche", "Artboard"));
        let c = self.opt.board_color;
        let grew = self.d().is_some_and(|d| d.doc.rect().union(&r) != d.doc.rect());
        if self.edit(&name, |d, _| d.add_board(&name, r, c)) && grew {
            self.refit(false);
        }
    }
    /// Setzt eine Zeichenfläche fester Größe rechts neben alle anderen.
    pub fn board_beside(&mut self, w: u32, h: u32) {
        let Some(d) = self.d() else { return };
        let boards = d.doc.layers.iter().filter_map(|l| l.board).fold(IRect::EMPTY, |u, b| if u.is_empty() { b.rect } else { u.union(&b.rect) });
        let r = if boards.is_empty() { IRect::from_size(0, 0, w, h) } else { IRect::from_size(boards.x1 + (w as i32 / 12).clamp(20, 200), boards.y0, w, h) };
        self.add_board(r);
        self.refit(true);
    }
    pub fn add_slices(&mut self, v: Vec<IRect>) {
        self.edit(t("Slice", "Slice"), |d, _| {
            let full = d.rect();
            let n = d.slices.len();
            for r in v.iter().map(|r| r.intersect(&full)).filter(|r| !r.is_empty()) {
                let i = d.slices.len() + 1;
                d.slices.push(Slice { name: format!("Slice {i}"), rect: r });
            }
            d.slices.len() > n
        });
        self.x.slice = self.d().and_then(|d| d.doc.slices.len().checked_sub(1));
    }
    /// Teilt das Bild an den Hilfslinien.
    pub fn slices_from_guides(&mut self) {
        let Some(d) = self.d() else { return };
        let cut = |g: &[f32], len: u32| {
            let mut v: Vec<i32> = g.iter().map(|g| g.round() as i32).filter(|g| *g > 0 && *g < len as i32).collect();
            v.extend([0, len as i32]);
            v.sort_unstable();
            v.dedup();
            v
        };
        let (xs, ys) = (cut(&d.doc.guides_v, d.doc.width), cut(&d.doc.guides_h, d.doc.height));
        let v = ys.windows(2).flat_map(|y| xs.windows(2).map(|x| IRect::new(x[0], y[0], x[1], y[1])).collect::<Vec<_>>()).collect::<Vec<_>>();
        if v.len() < 2 {
            self.toast(t("Zuerst Hilfslinien aus den Linealen ins Bild ziehen.", "Drag guides out of the rulers first."));
            return;
        }
        self.add_slices(v);
    }
    pub fn delete_slice(&mut self) {
        if let Some(i) = self.x.slice.take() {
            self.edit(t("Slice löschen", "Delete Slice"), |d, _| {
                let ok = i < d.slices.len();
                if ok {
                    d.slices.remove(i);
                }
                ok
            });
        }
    }

    /// Schreibt jede Zeichenfläche oder jedes Slice in eine eigene Datei.
    pub fn export_areas(&mut self, slices: bool) {
        let Some(dir) = self.picker().set_title(t("Ordner für den Export", "Export Folder")).pick_folder() else { return };
        self.write_areas(slices, dir);
    }
    pub fn write_areas(&mut self, slices: bool, dir: PathBuf) {
        let Some(d) = self.d() else { return };
        let (doc, comp, f) = (d.doc.clone(), d.comp.clone(), self.opt.area_format);
        let title = stem(&d.title);
        self.spawn(t("Exportieren", "Exporting"), move || {
            let parts = area_images(&doc, &comp, slices);
            let mut used: Vec<String> = vec![];
            let mut res = Ok(parts.len());
            for (name, p) in parts {
                let mut n = clean_name(&if slices { format!("{title}_{name}") } else { name });
                while used.contains(&n) {
                    n.push('_');
                }
                let o = flat::ExportOptions { format: f, dpi: doc.dpi, transparency: f != flat::Format::Jpeg, ..Default::default() };
                let r = flat::encode(&p, &doc.color, &o).and_then(|b| io::write_atomic(&dir.join(format!("{n}.{}", f.ext())), &b));
                if let Err(e) = r {
                    res = Err(e);
                    break;
                }
                used.push(n);
            }
            Box::new(move |a: &mut App| match res {
                Ok(n) => a.toast(format!("{n} {}", t("Dateien geschrieben.", "files written."))),
                Err(e) => a.error(msg(e.message(de()))),
            })
        });
    }

    // ---- Notizen ----

    pub fn delete_note(&mut self) {
        if let Some(i) = self.x.note.take() {
            self.edit(t("Notiz löschen", "Delete Note"), |d, _| {
                let ok = i < d.notes.len();
                if ok {
                    d.notes.remove(i);
                }
                ok
            });
        }
    }
    /// Eingabefeld neben der gewählten Notiz.
    pub fn note_ui(&mut self, ctx: &Context, map: Map) {
        if self.tool != Tool::Note {
            self.x.note = None;
        }
        let shown = Id::unique("note-focus");
        let fresh = ctx.data(|d| d.get_temp::<usize>(shown));
        let Some((i, mut n)) = self.x.note.and_then(|i| self.d()?.doc.notes.get(i).map(|n| (i, n.clone()))) else {
            if fresh.is_some() {
                ctx.data_mut(|d| d.remove::<usize>(shown));
            }
            return;
        };
        // Erst nach dem Loslassen öffnen, sonst nimmt der Klick dem Feld den Fokus.
        let mouse = ctx.input(|i| i.pointer.any_down() || i.pointer.any_released());
        if matches!(self.act, Act::PinDrag { .. }) || (mouse && fresh != Some(i)) {
            return;
        }
        let k = tk();
        let (mut ch, mut del, mut close) = (false, false, false);
        Area::note(i).fixed_pos(map.scr(n.at) + vec2(16.0, -6.0)).constrain(true).show(ctx, |ui| {
            Frame::popup(ui.style()).fill(k.panel2).show(ui, |ui| {
                ui.set_width(230.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(Tool::Note.name()).font(semibold(12.0)));
                    ch |= color3_button(ui, &mut n.color, t("Farbe der Notiz", "Note color"));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = icon_button(ui, crate::icons::Icon::Close, 22.0, false, t("Schließen", "Close")).clicked();
                        del = icon_button(ui, crate::icons::Icon::Trash, 22.0, false, t("Notiz löschen", "Delete Note")).clicked();
                    });
                });
                let r = ui.add(TextEdit::multiline(&mut n.text).id_salt("note").desired_rows(4).desired_width(f32::INFINITY).hint_text(t("Notiz schreiben", "Write a note")));
                ch |= r.changed();
                if n.text.is_empty() && fresh != Some(i) {
                    r.request_focus();
                }
                ui.data_mut(|d| d.insert_temp(shown, i));
            });
        });
        if ch {
            self.tweak(t("Notiz bearbeiten", "Edit Note"), |d| if let Some(x) = d.notes.get_mut(i) { *x = n });
        }
        if del {
            self.delete_note();
        } else if close {
            self.x.note = None;
        }
    }

    // ---- Einblendungen ----

    pub fn extra_overlays(&self, ui: &Ui, p: &Painter, rect: Rect, map: Map) {
        let k = tk();
        let Some(d) = self.d() else { return };
        let doc = d.shown();
        let m = ui.input(|i| i.modifiers);
        let frame = |r: [f32; 4]| map.quad(r);
        let outline = |r: [Pos2; 4], c: Color32| {
            p.add(Shape::closed_line(r.to_vec(), Stroke::new(2.5, Color32::from_black_alpha(90))));
            p.add(Shape::closed_line(r.to_vec(), Stroke::new(1.0, c)));
        };
        let knobs = |r: [Pos2; 4]| {
            for q in (0..4).flat_map(|i| [r[i], r[i] + (r[(i + 1) % 4] - r[i]) * 0.5]) {
                p.rect(Rect::from_center_size(q, Vec2::splat(8.0)), 2.0, Color32::WHITE, Stroke::new(1.5, k.accent), StrokeKind::Middle);
            }
        };
        self.page_lines(&p.with_clip_rect(rect), &|q| map.scr(q));
        // Zeichenflächen tragen immer ihren Namen.
        let own = self.active_board().map(|l| l.id);
        for l in doc.layers.iter().filter(|l| l.visible) {
            let Some(b) = l.board else { continue };
            let r = frame(floats(b.rect));
            let on = own == Some(l.id);
            p.with_clip_rect(rect).text(r[0] - vec2(0.0, 4.0), Align2::LEFT_BOTTOM, &l.name, FontId::proportional(11.5), if on { k.accent2 } else { k.muted });
            if self.tool == Tool::Artboard {
                outline(r, if on { k.accent } else { Color32::from_white_alpha(150) });
                if on {
                    knobs(r);
                }
            }
        }
        // Rahmen: leere tragen ein Kreuz, der aktive seinen Umriss.
        let mine = doc.frame_of(doc.active);
        for l in doc.all_layers().into_iter().filter(|l| l.frame && l.visible) {
            let Some(v) = l.vector.as_ref() else { continue };
            let empty = l.children().is_none_or(Vec::is_empty);
            let on = mine == Some(l.id) && matches!(self.tool, Tool::Frame | Tool::Move);
            if !(empty || on || self.tool == Tool::Frame) {
                continue;
            }
            let c = if on { k.accent } else { Color32::from_gray(150) };
            if empty {
                let r = frame(floats(l.content_bounds()));
                p.line_segment([r[0], r[2]], Stroke::new(1.0, c.gamma_multiply(0.7)));
                p.line_segment([r[1], r[3]], Stroke::new(1.0, c.gamma_multiply(0.7)));
            }
            for s in &v.path {
                let pts: Vec<Pos2> = crate::canvas::flat(s).iter().map(|q| map.scr(*q)).collect();
                p.add(Shape::line(pts.clone(), Stroke::new(2.5, Color32::from_black_alpha(70))));
                p.add(Shape::line(pts, Stroke::new(1.0, c)));
            }
        }
        if self.tool == Tool::Slice {
            let c = Color32::from_rgb(0xff, 0x9f, 0x43);
            for (i, s) in doc.slices.iter().enumerate() {
                let r = frame(floats(s.rect));
                let on = self.x.slice == Some(i);
                if on {
                    p.add(Shape::convex_polygon(r.to_vec(), c.gamma_multiply(0.12), Stroke::NONE));
                }
                outline(r, c);
                let g = p.layout_no_wrap(s.name.clone(), FontId::proportional(10.5), Color32::BLACK);
                let tag = Rect::from_min_size(r[0], g.size() + vec2(8.0, 3.0));
                if tag.width() < r[0].distance(r[1]) {
                    p.rect_filled(tag, 0.0, c);
                    p.galley(tag.min + vec2(4.0, 1.5), g, Color32::BLACK);
                }
                if on {
                    knobs(r);
                }
            }
        }
        if let Act::AreaNew { from, to } = &self.act {
            let r = drag_rect(*from, *to, m.shift.then_some(1.0), false);
            outline(frame(r), Color32::WHITE);
            let at = ui.input(|i| i.pointer.latest_pos()).unwrap_or_default();
            p.text(at + vec2(16.0, 18.0), Align2::LEFT_TOP, format!("{:.0} × {:.0} px", r[2] - r[0], r[3] - r[1]), semibold(11.5), k.accent2);
        }
        if let (Tool::PerspCrop, Some(q)) = (self.tool, self.x.persp) {
            let v: Vec<Pos2> = q.iter().map(|c| map.scr(*c)).collect();
            let h = transform::rect_to_quad(1.0, 1.0, &q);
            let at = |x: f32, y: f32| map.scr(transform::map(&h, [x, y]));
            for i in 1..6 {
                let f = i as f32 / 6.0;
                for (a, b) in [(at(f, 0.0), at(f, 1.0)), (at(0.0, f), at(1.0, f))] {
                    p.line_segment([a, b], Stroke::new(2.0, Color32::from_black_alpha(50)));
                    p.line_segment([a, b], Stroke::new(1.0, Color32::from_white_alpha(130)));
                }
            }
            p.add(Shape::closed_line(v.clone(), Stroke::new(3.0, Color32::from_black_alpha(110))));
            p.add(Shape::closed_line(v.clone(), Stroke::new(1.5, Color32::WHITE)));
            for c in v {
                p.circle(c, 6.0, Color32::WHITE, Stroke::new(2.0, k.accent));
            }
        }
        if matches!(self.tool, Tool::Sampler | Tool::Eyedropper) {
            for (i, q) in doc.samplers.iter().enumerate() {
                let s = map.scr(*q);
                for (w, c) in [(3.0, Color32::from_black_alpha(150)), (1.4, Color32::WHITE)] {
                    p.circle_stroke(s, 7.0, Stroke::new(w, c));
                    for v in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
                        p.line_segment([s + v * 4.0, s + v * 11.0], Stroke::new(w, c));
                    }
                }
                let g = p.layout_no_wrap((i + 1).to_string(), semibold(11.5), Color32::WHITE);
                let r = Rect::from_min_size(s + vec2(9.0, 7.0), g.size()).expand2(vec2(3.0, 0.0));
                p.rect_filled(r, 3.0, Color32::from_black_alpha(160));
                p.galley(r.min + vec2(3.0, 0.0), g, Color32::WHITE);
            }
        }
        if self.tool == Tool::Count {
            for (ti, c) in doc.tallies.iter().enumerate() {
                let col = rgb(c.color).gamma_multiply(if ti == self.x.tally { 1.0 } else { 0.5 });
                for (i, q) in c.points.iter().enumerate() {
                    let s = map.scr(*q);
                    p.circle(s, 4.0, col, Stroke::new(1.0, Color32::from_black_alpha(160)));
                    let g = p.layout_no_wrap((i + 1).to_string(), semibold(12.0), col);
                    let r = Rect::from_min_size(s + vec2(6.0, -16.0), g.size()).expand2(vec2(3.0, 0.0));
                    p.rect_filled(r, 3.0, Color32::from_black_alpha(150));
                    p.galley(r.min + vec2(3.0, 0.0), g, col);
                }
            }
        }
        for (i, n) in doc.notes.iter().enumerate() {
            let c = map.scr(n.at);
            if !rect.expand(20.0).contains(c) {
                continue;
            }
            let r = Rect::from_center_size(c, vec2(18.0, 18.0));
            let on = self.x.note == Some(i);
            let ink = if pixelflop_core::buffer::luma(n.color[0], n.color[1], n.color[2]) > 120 { Color32::from_black_alpha(200) } else { Color32::WHITE };
            p.rect(r, CornerRadius { se: 7, ..CornerRadius::same(2) }, rgb(n.color), Stroke::new(if on { 2.0 } else { 1.0 }, if on { k.accent } else { Color32::from_black_alpha(140) }), StrokeKind::Outside);
            for j in 0..3 {
                p.hline(r.min.x + 4.0..=r.max.x - if j == 2 { 8.0 } else { 4.0 }, r.min.y + 5.0 + j as f32 * 4.0, Stroke::new(1.2, ink));
            }
            if !on && !n.text.is_empty() && ui.input(|i| i.pointer.latest_pos()).is_some_and(|q| r.contains(q)) {
                let g = p.layout(n.text.clone(), FontId::proportional(12.0), k.text, 220.0);
                let b = Rect::from_min_size(r.right_top() + vec2(8.0, 0.0), g.size()).expand2(vec2(8.0, 6.0));
                p.rect(b, 6.0, k.panel2, Stroke::new(1.0, k.border2), StrokeKind::Inside);
                p.galley(b.min + vec2(8.0, 6.0), g, k.text);
            }
        }
    }

    // ---- Muster und Pinselspitzen ----

    /// Eigene Muster; Unterordner sind Gruppen.
    pub fn own_patterns(&mut self) -> &mut Vec<(String, Arc<PixelBuf>, PathBuf)> {
        self.x.own.get_or_insert_with(|| {
            let Some(root) = pattern_dir() else { return vec![] };
            let list = |d: &std::path::Path| -> Vec<PathBuf> {
                let mut v: Vec<PathBuf> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect();
                v.sort();
                v
            };
            let png = |p: &PathBuf| p.extension().is_some_and(|e| e == "png");
            let top = list(&root);
            let mut v: Vec<(String, PathBuf)> = top.iter().filter(|p| png(p)).map(|p| (String::new(), p.clone())).collect();
            for d in top.iter().filter(|p| p.is_dir()) {
                let g = d.file_name().unwrap_or_default().to_string_lossy().into_owned();
                v.extend(list(d).into_iter().filter(png).map(|p| (g.clone(), p)));
            }
            v.into_iter()
                .filter_map(|(g, p)| {
                    let d = io::open_bytes(&std::fs::read(&p).ok()?, "png", "").ok()?.doc;
                    let l = d.layers.first()?;
                    Some((join(&g, &p.file_stem()?.to_string_lossy()), l.pixels.clone(), p))
                })
                .collect()
        })
    }
    /// Legt ein Muster an und gibt seinen Platz unter den eigenen zurück.
    pub fn add_pattern(&mut self, name: &str, p: &PixelBuf) -> Option<usize> {
        let (g, n) = split(name);
        let dir = if g.is_empty() { pattern_dir()? } else { pattern_dir()?.join(clean_name(g)) };
        let mut n = clean_name(n);
        let base = n.clone();
        let mut i = 2;
        while dir.join(format!("{n}.png")).exists() {
            n = format!("{base} {i}");
            i += 1;
        }
        let path = dir.join(format!("{n}.png"));
        self.own_patterns();
        if let Err(e) = write_pattern(&path, p) {
            self.error(msg(e.message(de())));
            return None;
        }
        let g = if g.is_empty() { String::new() } else { clean_name(g) };
        self.own_patterns().push((join(&g, &n), Arc::new(p.clone()), path));
        self.x.fresh_patterns = true;
        Some(self.own_patterns().len() - 1)
    }
    pub fn drop_pattern(&mut self, i: usize) {
        if i >= self.own_patterns().len() {
            return;
        }
        let (n, _, path) = self.own_patterns().remove(i);
        let _ = std::fs::remove_file(&path);
        // Der Ordner einer leeren Gruppe geht mit; gefüllte lässt das System stehen.
        if let Some(d) = path.parent().filter(|d| Some(d.to_path_buf()) != pattern_dir()) {
            let _ = std::fs::remove_dir(d);
        }
        self.x.pat.remove(&n);
        self.x.fresh_patterns = true;
        self.opt.pattern = 0;
    }
    pub fn move_pattern(&mut self, i: usize, name: &str) {
        let Some((old, p, _)) = self.own_patterns().get(i).cloned() else { return };
        if old != name && self.add_pattern(name, &p).is_some() {
            self.drop_pattern(i);
            // An den alten Platz, damit weitere Umbenennungen die richtigen treffen.
            if let Some(x) = self.own_patterns().pop() {
                self.own_patterns().insert(i, x);
            }
        }
    }
    /// Alle Muster: erst die mitgelieferten, dann die eigenen.
    pub fn patterns(&mut self) -> Vec<(String, Arc<PixelBuf>)> {
        let mut v: Vec<_> = tile::patterns().iter().map(|(d, e, p)| ((t(d, e)).to_string(), p.clone())).collect();
        v.extend(self.own_patterns().iter().map(|(n, p, _)| (n.clone(), p.clone())));
        v
    }
    /// Das gewählte Muster in den Farben des offenen Dokuments.
    pub fn pattern_tile(&mut self) -> Option<Arc<PixelBuf>> {
        let v = self.patterns();
        let p = v.get(self.opt.pattern).or(v.first())?.1.clone();
        let d = self.d()?;
        Some(Arc::new(d.doc.take(&p, &color::srgb())))
    }
    pub fn define_pattern(&mut self) {
        let Some(img) = self.sample_image(true) else { return };
        let r = self.d().map_or(IRect::EMPTY, |d| if d.doc.selection.is_some() { d.doc.selection_bounds() } else { d.doc.rect() });
        if r.is_empty() || r.w() > 4096 || r.h() > 4096 {
            self.toast(t("Ein Muster darf höchstens 4096 Pixel breit und hoch sein.", "A pattern can be at most 4096 pixels wide and high."));
            return;
        }
        let mut p = img.crop(r);
        p.set_depth(8);
        let n = self.own_patterns().len() + 1;
        let Some(i) = self.add_pattern(&format!("{} {n}", t("Muster", "Pattern")), &p) else { return };
        self.opt.pattern = tile::patterns().len() + i;
        let name = self.own_patterns()[i].0.clone();
        self.toast(format!("„{name}“ {}", t("ist jetzt im Musterstempel.", "is now in the pattern stamp.")));
    }
    pub fn pattern_tex(&mut self, ctx: &Context, name: &str, p: &PixelBuf) -> TextureId {
        self.x
            .pat
            .entry(name.to_string())
            .or_insert_with(|| {
                let img = ColorImage::from_rgba_unmultiplied([p.w as usize, p.h as usize], &p.data);
                ctx.load_texture("muster", img, TextureOptions { wrap_mode: TextureWrapMode::Repeat, ..TextureOptions::LINEAR })
            })
            .id()
    }

    pub fn define_tip(&mut self) {
        let Some(img) = self.sample_image(true) else { return };
        let sel = self.d().and_then(|d| d.doc.selection.clone());
        let name = format!("{} {}", t("Spitze", "Tip"), self.lib.brushes.iter().filter(|b| b.1.tip.is_some()).count() + 1);
        let Some(tip) = Tile::tip(&name, &img, sel.as_deref()) else {
            self.toast(t("Hier ist nichts Dunkles, aus dem eine Spitze werden könnte.", "There is nothing dark here to make a tip from."));
            return;
        };
        let size = tip.map.w.max(tip.map.h) as f32;
        let b = Brush { size: size.min(1000.0), spacing: 0.25, hardness: 1.0, tip: Some(tip), ..Default::default() };
        self.lib.add_brush(&name, b.clone());
        let x = if self.tool.paints() { self.tool } else { Tool::Brush };
        *self.opt.brush_mut(x) = b;
        self.set_tool(x);
        self.toast(format!("„{name}“ {}", t("ist jetzt bei den eigenen Pinseln.", "is now among your brushes.")));
    }
    /// Kleiner Probestrich, so wie der Pinsel wirklich malt.
    pub fn brush_sample(&mut self, ctx: &Context, key: &str, b: &Brush) -> TextureId {
        if self.x.tex.len() > 400 {
            self.x.tex.clear();
        }
        self.x
            .tex
            .entry(format!("pinsel {key}"))
            .or_insert_with(|| {
                let (w, h) = (112u32, 60u32);
                let size = (b.size * 0.36).clamp(3.0, 26.0);
                let f = size / b.size.max(1.0);
                let mut b = Brush { size, smoothing: 0.0, pressure_size: false, ..b.clone() };
                b.grain_scale = (b.grain_scale * f).max(0.3);
                if let Some(u) = &mut b.dual {
                    u.size = (u.size * f).max(2.0);
                }
                b.scatter = b.scatter.min(1.6);
                let mut p = PixelBuf::new(w, h);
                let mut s = Brushing::new(paint::PaintKind::Brush, b, [255, 255, 255, 255], Arc::new(p.clone()));
                s.back = [120, 160, 255, 255].into();
                for i in 0..=40 {
                    let f = i as f32 / 40.0;
                    s.to(&mut p, [14.0 + f * (w as f32 - 28.0), h as f32 / 2.0 - (f * std::f32::consts::TAU).sin() * 11.0], 1.0);
                }
                s.finish(&mut p);
                ctx.load_texture("pinsel", ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &p.data), TextureOptions::LINEAR)
            })
            .id()
    }
}

impl Area {
    fn note(i: usize) -> eframe::egui::Area {
        eframe::egui::Area::new(Id::unique(("note", i))).order(Order::Foreground)
    }
}

pub fn new_tally(i: usize) -> Tally {
    Tally { name: format!("{} {}", t("Zählung", "Count"), i + 1), color: TALLY_COLORS[i % TALLY_COLORS.len()], points: vec![] }
}

/// Dateinamen ohne Zeichen, die ein Betriebssystem ablehnt.
pub fn clean_name(s: &str) -> String {
    let n: String = s.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let n = n.trim().trim_matches('.').to_string();
    if n.is_empty() { "Bild".into() } else { n }
}

/// Bilder aller Zeichenflächen oder Slices.
pub fn area_images(doc: &Document, comp: &pixelflop_core::compose::Compositor, slices: bool) -> Vec<(String, PixelBuf)> {
    let _ = Proof::default();
    if slices {
        return doc.slices.iter().map(|s| (s.name.clone(), comp.render(doc, s.rect.intersect(&doc.rect())))).filter(|s| s.1.w > 0).collect();
    }
    let boards: Vec<&Layer> = doc.layers.iter().filter(|l| l.board.is_some() && l.visible).collect();
    boards.into_iter().filter_map(|l| l.board.map(|b| (l.name.clone(), comp.render_layers(doc, std::slice::from_ref(l), b.rect)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_pull_their_sides() {
        let r = IRect::new(10, 10, 50, 40);
        assert_eq!(pulled(r, 8, 5, 6), IRect::new(15, 16, 55, 46));
        assert_eq!(pulled(r, 0, 5, 6), IRect::new(15, 16, 50, 40));
        assert_eq!(pulled(r, 3, 5, 6), IRect::new(10, 10, 55, 40));
        assert_eq!(pulled(r, 5, 5, -100), IRect::new(10, 10, 50, 11));
        assert!(convex(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]));
        assert!(!convex(&[[0.0, 0.0], [10.0, 0.0], [3.0, 3.0], [0.0, 10.0]]));
        assert_eq!(clean_name("a/b: c"), "a_b_ c");
    }
}
