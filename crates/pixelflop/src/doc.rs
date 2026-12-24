//! Ein geöffnetes Dokument mit Ansicht, Protokoll und den Kacheln für die Grafikkarte.

use eframe::egui::*;
use pixelflop_core::buffer::{IRect, Mask, PixelBuf};
use pixelflop_core::compose::Compositor;
use pixelflop_core::document::{Document, LayerId, LayerKind};
use pixelflop_core::history::History;
use pixelflop_core::io::Note;
use pixelflop_core::shape::SubPath;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Worauf Malwerkzeuge wirken.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    Pixels,
    Mask,
}

/// Was die Leinwand zeigt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Show {
    Image,
    /// Einer der drei Farbkanäle.
    Color(usize),
    /// Alphakanal des Dokuments.
    Alpha(usize),
    /// Maske einer Ebene.
    Mask(LayerId),
}

#[derive(Debug, Clone, Copy)]
pub struct View {
    /// Physische Bildschirmpixel je Bildpixel.
    pub zoom: f32,
    /// Dokumentpunkt in der Mitte der Ansicht.
    pub center: [f32; 2],
}

const CELL: i32 = 256;
const TILE: i32 = 512;

struct Tile {
    tex: TextureHandle,
    fresh: bool,
}

/// Zusammengerechnetes Bild und seine Texturen. Gerechnet wird nur, was sichtbar und veraltet ist.
pub struct Tiles {
    comp: PixelBuf,
    cols: i32,
    stale: Vec<IRect>,
    tex: HashMap<(u32, i32, i32), Tile>,
    level: u32,
}

impl Tiles {
    fn new() -> Self {
        Self { comp: PixelBuf::new(0, 0), cols: 0, stale: vec![], tex: HashMap::new(), level: 0 }
    }
    fn fit(&mut self, w: u32, h: u32) {
        if self.comp.w == w && self.comp.h == h {
            return;
        }
        self.comp = PixelBuf::new(w, h);
        self.cols = (w as i32 + CELL - 1) / CELL;
        let rows = (h as i32 + CELL - 1) / CELL;
        let full = self.comp.rect();
        self.stale = (0..self.cols * rows).map(|i| IRect::from_size(i % self.cols * CELL, i / self.cols * CELL, CELL as u32, CELL as u32).intersect(&full)).collect();
        self.tex.clear();
    }
    fn cells(&self, r: IRect) -> Vec<usize> {
        let r = r.intersect(&self.comp.rect());
        if r.is_empty() {
            return vec![];
        }
        let mut v = vec![];
        for y in r.y0 / CELL..=(r.y1 - 1) / CELL {
            for x in r.x0 / CELL..=(r.x1 - 1) / CELL {
                v.push((y * self.cols + x) as usize);
            }
        }
        v
    }
    fn touch(&mut self, r: IRect) {
        for i in self.cells(r) {
            let cell = IRect::from_size(i as i32 % self.cols * CELL, i as i32 / self.cols * CELL, CELL as u32, CELL as u32);
            let part = cell.intersect(&r).intersect(&self.comp.rect());
            self.stale[i] = if self.stale[i].is_empty() { part } else { self.stale[i].union(&part) };
        }
        self.retexture(r);
    }
    /// Texturen neu füllen, ohne das Bild neu zu rechnen.
    fn retexture(&mut self, r: IRect) {
        for ((l, x, y), t) in &mut self.tex {
            let s = TILE << l;
            if !IRect::new(x * s, y * s, (x + 1) * s, (y + 1) * s).intersect(&r).is_empty() {
                t.fresh = false;
            }
        }
    }
    fn compose(&mut self, r: IRect, doc: &Document, c: &Compositor) {
        let cells = self.cells(r);
        let need = cells.iter().fold(IRect::EMPTY, |a, i| if self.stale[*i].is_empty() { a } else if a.is_empty() { self.stale[*i] } else { a.union(&self.stale[*i]) });
        if need.is_empty() {
            return;
        }
        let b = c.render(doc, need);
        self.comp.blit(&b, need.x0, need.y0);
        for i in cells {
            self.stale[i] = IRect::EMPTY;
        }
    }
}

/// Verkleinert einen Ausschnitt um den Faktor 2^level.
fn shrink(p: &PixelBuf, r: IRect, level: u32) -> PixelBuf {
    use rayon::prelude::*;
    if level == 0 {
        return p.crop(r);
    }
    let f = 1i32 << level;
    let (w, h) = ((r.w() + f - 1) / f, (r.h() + f - 1) / f);
    let mut out = PixelBuf::new(w as u32, h as u32);
    out.data.par_chunks_mut(w as usize * 4).enumerate().for_each(|(y, row)| {
        for (x, o) in row.chunks_exact_mut(4).enumerate() {
            let (x0, y0) = (r.x0 + x as i32 * f, r.y0 + y as i32 * f);
            let (x1, y1) = ((x0 + f).min(r.x1), (y0 + f).min(r.y1));
            let mut s = [0u32; 4];
            for yy in y0..y1 {
                let i = p.idx(x0 as u32, yy as u32);
                for q in p.data[i..i + (x1 - x0) as usize * 4].chunks_exact(4) {
                    let a = q[3] as u32;
                    s[0] += q[0] as u32 * a;
                    s[1] += q[1] as u32 * a;
                    s[2] += q[2] as u32 * a;
                    s[3] += a;
                }
            }
            if let Some(n) = std::num::NonZeroU32::new(s[3]) {
                for c in 0..3 {
                    o[c] = (s[c] / n) as u8;
                }
                o[3] = (s[3] / ((x1 - x0) * (y1 - y0)) as u32) as u8;
            }
        }
    });
    out
}

pub struct Thumb {
    key: (usize, usize),
    pub tex: TextureHandle,
}

pub struct Doc {
    pub uid: u64,
    pub doc: Document,
    pub hist: History,
    pub path: Option<PathBuf>,
    pub title: String,
    /// Kennung des zuletzt gespeicherten Protokollschritts.
    pub saved: Option<u64>,
    pub autosaved: u64,
    pub view: Option<View>,
    pub comp: Arc<Compositor>,
    pub tiles: Tiles,
    /// Vorschau eines Dialogs, ersetzt nur die Anzeige.
    pub preview: Option<Document>,
    pub target: Target,
    pub show: Show,
    /// Maskierungsmodus: die Auswahl wird als rote Überdeckung bemalt.
    pub quick: bool,
    pub path_work: Vec<SubPath>,
    /// Wird der letzte Teilpfad noch gezeichnet?
    pub pen_open: bool,
    pub pen_sel: Option<(usize, usize)>,
    pub notes: Vec<Note>,
    ants: Option<(Arc<Mask>, Vec<[[i32; 2]; 2]>)>,
    thumbs: HashMap<(LayerId, bool), Thumb>,
    over: Option<(u64, TextureHandle)>,
    /// Schritt für den Protokollpinsel.
    pub brush_source: usize,
}

impl Doc {
    pub fn new(doc: Document, title: String, path: Option<PathBuf>, first: &str, steps: usize) -> Self {
        let mut hist = History::new(first, doc.clone());
        hist.max_steps = steps;
        let saved = path.is_some().then_some(0);
        Self {
            uid: pixelflop_core::document::new_id(),
            doc,
            hist,
            path,
            title,
            saved,
            autosaved: 0,
            view: None,
            comp: Arc::default(),
            tiles: Tiles::new(),
            preview: None,
            target: Target::Pixels,
            show: Show::Image,
            quick: false,
            path_work: vec![],
            pen_open: false,
            pen_sel: None,
            notes: vec![],
            ants: None,
            thumbs: HashMap::new(),
            over: None,
            brush_source: 0,
        }
    }
    pub fn shown(&self) -> &Document {
        self.preview.as_ref().unwrap_or(&self.doc)
    }
    /// Neue, nie veränderte Dokumente gelten als sauber.
    pub fn dirty(&self) -> bool {
        let id = self.hist.current().id;
        match self.saved {
            Some(s) => s != id,
            None => id != 0,
        }
    }
    pub fn touch(&mut self, r: IRect) {
        self.tiles.touch(r);
    }
    pub fn touch_all(&mut self) {
        let r = IRect::new(0, 0, i32::MAX / 2, i32::MAX / 2);
        self.tiles.touch(r);
    }
    /// Anzeige auffrischen, wenn sich nur Überdeckung oder Kanalansicht ändern.
    pub fn retexture(&mut self) {
        self.tiles.retexture(IRect::new(0, 0, i32::MAX / 2, i32::MAX / 2));
    }
    pub fn commit(&mut self, name: &str) {
        self.hist.push(name, &self.doc);
        self.after_change();
    }
    pub fn commit_merged(&mut self, name: &str) {
        self.hist.push_merged(name, &self.doc);
        // Der zusammengefasste Schritt kann der gespeicherte gewesen sein; seine Kennung ist neu.
        self.after_change();
    }
    pub fn goto(&mut self, i: usize) {
        self.doc = self.hist.goto(i);
        self.preview = None;
        self.after_change();
        self.touch_all();
    }
    /// Hält Ziel und Ansicht gültig, wenn Ebenen verschwinden oder wechseln.
    pub fn after_change(&mut self) {
        self.thumbs.clear();
        let has_mask = self.doc.active_layer().is_some_and(|l| l.mask.is_some());
        if !has_mask {
            self.target = Target::Pixels;
        }
        let ok = match self.show {
            Show::Mask(id) => self.doc.layer(id).is_some_and(|l| l.mask.is_some()),
            Show::Alpha(i) => i < self.doc.channels.len(),
            _ => true,
        };
        if !ok {
            self.show = Show::Image;
            self.retexture();
        }
        if self.quick && self.doc.selection.is_none() {
            self.quick = false;
            self.retexture();
        }
        self.brush_source = self.brush_source.min(self.hist.entries.len() - 1);
    }
    pub fn select_layer(&mut self, id: LayerId) {
        self.doc.select_layer(id);
        // Einstellungsebenen haben keine Pixel, dort malt man in die Maske.
        let l = self.doc.layer(id);
        self.target = if l.is_some_and(|l| l.mask.is_some() && matches!(l.kind, LayerKind::Adjustment(_) | LayerKind::Fill(_))) { Target::Mask } else { Target::Pixels };
    }

    /// Umriss der Auswahl, gemerkt bis sich die Auswahl ändert.
    pub fn ants(&mut self) -> &[[[i32; 2]; 2]] {
        let Some(s) = self.shown().selection.clone() else { return &[] };
        if self.ants.as_ref().is_none_or(|a| !Arc::ptr_eq(&a.0, &s)) {
            let o = pixelflop_core::selection::outline(&s);
            self.ants = Some((s, o));
        }
        self.ants.as_ref().map_or(&[], |a| &a.1)
    }
    /// Verwirft den gemerkten Umriss, wenn dieselbe Maske an Ort und Stelle bemalt wurde.
    pub fn forget_ants(&mut self) {
        self.ants = None;
    }

    /// Kleine Vorschau einer Ebene oder ihrer Maske.
    pub fn thumb(&mut self, ctx: &Context, id: LayerId, mask: bool) -> Option<TextureId> {
        let l = self.shown().layer(id)?;
        let (w, h) = (self.shown().width as f32, self.shown().height as f32);
        let k = 40.0 / w.max(h);
        let (tw, th) = (((w * k) as usize).max(1), ((h * k) as usize).max(1));
        let key = match (&l.mask, mask) {
            (Some(m), true) => (Arc::as_ptr(&m.data) as usize, (m.x as usize) << 20 ^ m.y as usize),
            (None, true) => return None,
            _ => (Arc::as_ptr(&l.pixels) as usize, (l.x as usize) << 20 ^ l.y as usize),
        };
        if let Some(t) = self.thumbs.get(&(id, mask)) {
            if t.key == key {
                return Some(t.tex.id());
            }
        }
        let mut data = Vec::with_capacity(tw * th * 4);
        for y in 0..th {
            for x in 0..tw {
                let (dx, dy) = (((x as f32 + 0.5) / k) as i32, ((y as f32 + 0.5) / k) as i32);
                if let (Some(m), true) = (&l.mask, mask) {
                    let v = m.at(dx, dy);
                    data.extend([v, v, v, 255]);
                } else {
                    data.extend(l.pixels.get(dx - l.x, dy - l.y));
                }
            }
        }
        let img = ColorImage::from_rgba_unmultiplied([tw, th], &data);
        let tex = ctx.load_texture("thumb", img, TextureOptions::LINEAR);
        let tid = tex.id();
        self.thumbs.insert((id, mask), Thumb { key, tex });
        Some(tid)
    }

    /// Verkleinertes Gesamtbild für den Navigator, erneuert nach jedem Schritt.
    pub fn overview(&mut self, ctx: &Context) -> Option<TextureId> {
        let id = self.hist.current().id;
        if self.over.as_ref().is_none_or(|o| o.0 != id) {
            let b = self.comp.flatten(&self.doc);
            let level = (b.w.max(b.h) as f32 / 500.0).log2().ceil().max(0.0) as u32;
            let s = shrink(&b, b.rect(), level);
            let img = ColorImage::from_rgba_unmultiplied([s.w as usize, s.h as usize], &s.data);
            self.over = Some((id, ctx.load_texture("overview", img, TextureOptions::LINEAR)));
        }
        self.over.as_ref().map(|o| o.1.id())
    }

    /// Zeichnet das Bild. `to_screen` bildet Dokumentpunkte auf Bildschirmpunkte ab.
    /// Gibt zurück, ob noch Kacheln fehlen.
    pub fn paint(&mut self, p: &Painter, to_screen: &dyn Fn([f32; 2]) -> Pos2, visible: IRect, zoom: f32) -> bool {
        let doc = self.preview.as_ref().unwrap_or(&self.doc);
        self.tiles.fit(doc.width, doc.height);
        let full = doc.rect();
        let visible = visible.intersect(&full);
        let level = if zoom >= 1.0 { 0 } else { (1.0 / zoom).log2().floor().clamp(0.0, 6.0) as u32 };
        let s = TILE << level;
        let opts = TextureOptions { magnification: if zoom >= 2.0 { TextureFilter::Nearest } else { TextureFilter::Linear }, minification: TextureFilter::Linear, ..Default::default() };
        let mut pending = false;
        if !visible.is_empty() {
            let start = Instant::now();
            let mut done = 0;
            // Erst die Mitte, dann nach außen.
            let mut want: Vec<(i32, i32)> = (visible.y0 / s..=(visible.y1 - 1) / s).flat_map(|y| (visible.x0 / s..=(visible.x1 - 1) / s).map(move |x| (x, y))).collect();
            let (cx, cy) = ((visible.x0 + visible.x1) / 2, (visible.y0 + visible.y1) / 2);
            want.sort_by_key(|(x, y)| (x * s + s / 2 - cx).abs().max((y * s + s / 2 - cy).abs()));
            for (x, y) in want {
                if self.tiles.tex.get(&(level, x, y)).is_some_and(|t| t.fresh) {
                    continue;
                }
                if done > 0 && start.elapsed() > Duration::from_millis(22) {
                    pending = true;
                    break;
                }
                done += 1;
                let r = IRect::new(x * s, y * s, (x + 1) * s, (y + 1) * s).intersect(&full);
                self.tiles.compose(r, doc, &self.comp);
                let mut b = shrink(&self.tiles.comp, r, level);
                overlay(&mut b, r, level, doc, self.show, self.quick);
                let img = ColorImage::from_rgba_unmultiplied([b.w as usize, b.h as usize], &b.data);
                match self.tiles.tex.get_mut(&(level, x, y)) {
                    Some(t) => {
                        t.tex.set(img, opts);
                        t.fresh = true;
                    }
                    None => {
                        let tex = p.ctx().load_texture("tile", img, opts);
                        self.tiles.tex.insert((level, x, y), Tile { tex, fresh: true });
                    }
                }
            }
        }
        if !pending {
            self.tiles.level = level;
            // Unsichtbare Kacheln freigeben, sobald es viele werden.
            let far = visible.expand(s);
            let crowded = self.tiles.tex.len() > 96;
            self.tiles.tex.retain(|(l, x, y), _| *l == level && (!crowded || !IRect::new(x * s, y * s, (x + 1) * s, (y + 1) * s).intersect(&far).is_empty()));
        }
        // Bis alles fertig ist, liegt die vorige Zoomstufe darunter.
        for pass in [self.tiles.level, level] {
            for ((l, x, y), t) in &self.tiles.tex {
                if *l != pass {
                    continue;
                }
                let s = TILE << l;
                let r = IRect::new(x * s, y * s, (x + 1) * s, (y + 1) * s).intersect(&full);
                let sr = Rect::from_min_max(to_screen([r.x0 as f32, r.y0 as f32]), to_screen([r.x1 as f32, r.y1 as f32]));
                if !sr.intersects(p.clip_rect()) {
                    continue;
                }
                let f = (1 << l) as f32;
                let [tw, th] = t.tex.resolution();
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(r.w() as f32 / f / tw as f32, r.h() as f32 / f / th as f32));
                let mut m = Mesh::with_texture(t.tex.id());
                m.add_rect_with_uv(sr, uv, Color32::WHITE);
                p.add(m);
            }
            if self.tiles.level == level {
                break;
            }
        }
        pending
    }
}

/// Kanalansicht und rote Maskenüberdeckung.
fn overlay(b: &mut PixelBuf, r: IRect, level: u32, doc: &Document, show: Show, quick: bool) {
    let f = 1i32 << level;
    let at = |i: usize, w: u32| (r.x0 + (i as i32 % w as i32) * f + f / 2, r.y0 + (i as i32 / w as i32) * f + f / 2);
    let w = b.w;
    let mut grey = |v: &dyn Fn(i32, i32) -> u8| {
        for (i, p) in b.data.chunks_exact_mut(4).enumerate() {
            let (x, y) = at(i, w);
            let v = v(x.min(r.x1 - 1), y.min(r.y1 - 1));
            p.copy_from_slice(&[v, v, v, 255]);
        }
    };
    match show {
        Show::Image => {}
        Show::Color(c) => b.data.chunks_exact_mut(4).for_each(|p| {
            let v = p[c];
            p[0..3].fill(v);
        }),
        Show::Alpha(i) => {
            if let Some(c) = doc.channels.get(i) {
                grey(&|x, y| c.data.get(x, y));
            }
        }
        Show::Mask(id) => {
            if let Some(m) = doc.layer(id).and_then(|l| l.mask.as_ref()) {
                grey(&|x, y| m.at(x, y));
            }
        }
    }
    if let (true, Some(s)) = (quick, &doc.selection) {
        tint(b, |i| {
            let (x, y) = at(i, w);
            s.get(x.min(r.x1 - 1), y.min(r.y1 - 1))
        });
    }
}
fn tint(b: &mut PixelBuf, sel: impl Fn(usize) -> u8) {
    for (i, p) in b.data.chunks_exact_mut(4).enumerate() {
        let k = (255 - sel(i) as u32) * 128 / 255;
        for (c, t) in [240u32, 40, 60].into_iter().enumerate() {
            p[c] = ((p[c] as u32 * (255 - k) + t * k) / 255) as u8;
        }
        p[3] = p[3].max(k as u8);
    }
}

/// Auswahl mit der ganzen Fläche, falls keine besteht.
pub fn full_mask(d: &Document) -> Mask {
    d.selection.as_deref().cloned().unwrap_or_else(|| Mask::new(d.width, d.height, 255))
}
