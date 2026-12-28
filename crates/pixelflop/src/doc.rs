//! Ein geöffnetes Dokument mit Ansicht, Protokoll und den Kacheln für die Grafikkarte.

use eframe::egui::*;
use pixelflop_core::buffer::{IRect, Mask, PixelBuf};
use pixelflop_core::color::{self, Intent, Profile, Proof, Vision};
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
    /// Alpha- oder Volltonkanal des Dokuments.
    Channel(usize),
}

/// Graubild, das statt der Ebene bemalt wird.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Grey {
    /// Maskierungsmodus: die Auswahl selbst.
    Quick,
    Mask,
    Channel(usize),
}
impl Grey {
    /// Inhalt mit seiner Lage im Bild. Volltonkanäle erscheinen wie ein Druckauszug: Schwarz ist volle Farbe.
    pub fn get(self, d: &Document) -> Option<(Arc<Mask>, i32, i32)> {
        Some(match self {
            Grey::Quick => (d.selection.clone().unwrap_or_else(|| Arc::new(full_mask(d))), 0, 0),
            Grey::Mask => d.active_layer()?.mask.as_ref().map(|m| (m.data.clone(), m.x, m.y))?,
            Grey::Channel(i) => {
                let c = d.channels.get(i)?;
                let mut m = c.data.clone();
                if c.spot.is_some() {
                    Arc::make_mut(&mut m).invert();
                }
                (m, 0, 0)
            }
        })
    }
    pub fn set(self, d: &mut Document, mut m: Mask) -> bool {
        match self {
            Grey::Quick => d.selection = Some(Arc::new(m)),
            Grey::Mask => match d.active_mut().and_then(|l| l.mask.as_mut()) {
                Some(k) => k.data = Arc::new(m),
                None => return false,
            },
            Grey::Channel(i) => match d.channels.get_mut(i) {
                Some(c) => {
                    if c.spot.is_some() {
                        m.invert();
                    }
                    c.data = Arc::new(m);
                }
                None => return false,
            },
        }
        true
    }
    /// Übernimmt nur den Ausschnitt `r` aus einem Graubild.
    pub fn patch(self, d: &mut Document, buf: &PixelBuf, r: IRect) {
        if r.is_empty() {
            return;
        }
        let (w, h) = (d.width, d.height);
        let mut flip = 0;
        let m = match self {
            Grey::Quick => d.selection.get_or_insert_with(|| Arc::new(Mask::new(w, h, 255))),
            Grey::Mask => match d.active_mut().and_then(|l| l.mask.as_mut()) {
                Some(m) => &mut m.data,
                None => return,
            },
            Grey::Channel(i) => match d.channels.get_mut(i) {
                Some(c) => {
                    flip = if c.spot.is_some() { 255 } else { 0 };
                    &mut c.data
                }
                None => return,
            },
        };
        let m = Arc::make_mut(m);
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                m.set(x, y, buf.get(x, y)[0] ^ flip);
            }
        }
    }
}

/// Was die Leinwand zeigt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Show {
    Image,
    /// Ein Farbkanal in Dokumentwerten, bei CMYK ein Druckauszug.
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
    /// Drehung der Ansicht im Uhrzeigersinn, im Bogenmaß. Das Bild selbst bleibt, wie es ist.
    pub angle: f32,
    /// Seitenverkehrt zeigen.
    pub flip: bool,
    /// Beim nächsten Zeichnen neu einpassen.
    pub fit: bool,
}
impl View {
    pub fn new(zoom: f32, center: [f32; 2]) -> Self {
        Self { zoom, center, angle: 0.0, flip: false, fit: false }
    }
    pub fn turned(&self) -> bool {
        self.angle != 0.0
    }
    /// Platzbedarf eines Rechtecks in dieser Drehung.
    pub fn span(&self, w: f32, h: f32) -> [f32; 2] {
        let (s, c) = self.angle.sin_cos();
        [w * c.abs() + h * s.abs(), w * s.abs() + h * c.abs()]
    }
}

const CELL: i32 = 256;
const TILE: i32 = 512;
/// So groß sind die Stücke höchstens, aus denen eine Kachel nach und nach entsteht, in Bildpunkten.
const BLOCK: i32 = 2048;

/// Ausschnitt des Bilds in einer Verkleinerungsstufe. Neu gefüllt werden nur die veralteten Stücke.
struct Tile {
    tex: TextureHandle,
    /// Lage im Bild
    r: IRect,
    /// Verkleinerung 2^n
    level: u32,
    /// Veraltete Teile, je Stück einer
    stale: Vec<IRect>,
}
impl Tile {
    fn new(ctx: &Context, r: IRect, level: u32, opts: TextureOptions) -> Self {
        let size = [r.w(), r.h()].map(|v| (v as usize).div_ceil(1 << level));
        let mut t = Self { tex: ctx.load_texture("tile", ColorImage::filled(size, Color32::TRANSPARENT), opts), r, level, stale: vec![IRect::EMPTY; (r.w().div_euclid(BLOCK) + 1) as usize * (r.h().div_euclid(BLOCK) + 1) as usize] };
        t.touch(r);
        t
    }
    fn touch(&mut self, r: IRect) {
        let r = r.intersect(&self.r);
        if r.is_empty() {
            return;
        }
        let cols = self.r.w().div_euclid(BLOCK) + 1;
        for y in (r.y0 - self.r.y0) / BLOCK..=(r.y1 - 1 - self.r.y0) / BLOCK {
            for x in (r.x0 - self.r.x0) / BLOCK..=(r.x1 - 1 - self.r.x0) / BLOCK {
                let b = IRect::from_size(self.r.x0 + x * BLOCK, self.r.y0 + y * BLOCK, BLOCK as u32, BLOCK as u32).intersect(&r);
                let s = &mut self.stale[(y * cols + x) as usize];
                *s = s.union(&b);
            }
        }
    }
    fn fresh(&self) -> bool {
        self.stale.iter().all(IRect::is_empty)
    }
}
/// Bis wann in diesem Bild gerechnet wird. Ein Stück kommt immer dran.
struct Budget {
    end: Instant,
    used: bool,
}
impl Budget {
    fn new(ms: u64) -> Self {
        Self { end: Instant::now() + Duration::from_millis(ms), used: false }
    }
    fn next(&mut self) -> bool {
        !std::mem::replace(&mut self.used, true) || Instant::now() < self.end
    }
}
/// Was gezeigt wird.
/// Farbige Überdeckung für die Auswahl.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Veil {
    None,
    /// Maskierungsmodus: rot über allem, was nicht ausgewählt ist.
    Rest,
    /// Auswahlpinsel: diese Farbe über dem Ausgewählten.
    Picked([u8; 3]),
}
struct Look<'a> {
    doc: &'a Document,
    comp: &'a Compositor,
    show: Show,
    veil: Veil,
    proof: Proof,
}

/// Zusammengerechnetes Bild und seine Texturen. Gerechnet wird nur, was sichtbar und veraltet ist.
pub struct Tiles {
    comp: PixelBuf,
    cols: i32,
    stale: Vec<IRect>,
    tex: HashMap<(Level, i32, i32), Tile>,
    /// Zuletzt fertige Stufe je Fenster.
    levels: HashMap<usize, Level>,
    /// Verkleinertes Gesamtbild für den Navigator
    over: Option<Tile>,
}
/// Verkleinerung 2^n und ob einzelne Pixel hart gezeigt werden.
type Level = (u32, bool);

impl Tiles {
    fn new() -> Self {
        Self { comp: PixelBuf::new(0, 0), cols: 0, stale: vec![], tex: HashMap::new(), levels: HashMap::new(), over: None }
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
        self.over = None;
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
    /// Vergisst geschlossene Fenster.
    pub fn only(&mut self, slots: usize) {
        self.levels.retain(|k, _| *k < slots);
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
        self.tex.values_mut().chain(&mut self.over).for_each(|t| t.touch(r));
    }
    /// Füllt die veralteten Stücke einer Kachel, die nächsten zu `c` zuerst. Gibt zurück, ob alles fertig ist.
    fn fill(&mut self, t: &mut Tile, l: &Look, c: [i32; 2], opts: TextureOptions, time: &mut Budget) -> bool {
        let f = 1 << t.level;
        let mut todo: Vec<usize> = (0..t.stale.len()).filter(|i| !t.stale[*i].is_empty()).collect();
        todo.sort_by_key(|i| {
            let r = t.stale[*i];
            ((r.x0 + r.x1) / 2 - c[0]).abs().max(((r.y0 + r.y1) / 2 - c[1]).abs())
        });
        for i in todo {
            if !time.next() {
                return false;
            }
            // Ganze Bildpunkte der Verkleinerung, die Kachel beginnt immer auf einem.
            let s = std::mem::replace(&mut t.stale[i], IRect::EMPTY);
            let r = IRect::new(s.x0.div_euclid(f) * f, s.y0.div_euclid(f) * f, (s.x1 + f - 1).div_euclid(f) * f, (s.y1 + f - 1).div_euclid(f) * f).intersect(&t.r);
            self.compose(r, l.doc, l.comp, l.show, &l.proof);
            let mut b = shrink(&self.comp, r, t.level);
            overlay(&mut b, r, t.level, l.doc, l.show, l.veil);
            let img = ColorImage::from_rgba_unmultiplied([b.w as usize, b.h as usize], &b.data);
            t.tex.set_partial([((r.x0 - t.r.x0) / f) as usize, ((r.y0 - t.r.y0) / f) as usize], img, opts);
        }
        true
    }
    /// Rechnet Veraltetes neu. Das Zwischenbild ist fertig für den Bildschirm: 8 Bit im Profil des Monitors, sonst sRGB.
    fn compose(&mut self, r: IRect, doc: &Document, c: &Compositor, show: Show, proof: &Proof) {
        let cells = self.cells(r);
        let need = cells.iter().fold(IRect::EMPTY, |a, i| if self.stale[*i].is_empty() { a } else if a.is_empty() { self.stale[*i] } else { a.union(&self.stale[*i]) });
        if need.is_empty() {
            return;
        }
        let b = match show {
            Show::Color(ch) => plate(&c.preview(doc, need), ch),
            _ => c.view(doc, need, &Proof { screen: crate::system::screen(), ..proof.clone() }),
        };
        self.comp.blit(&b, need.x0, need.y0);
        for i in cells {
            self.stale[i] = IRect::EMPTY;
        }
    }
}

/// Wie viele Farbkanäle sich einzeln ansehen lassen.
pub fn plates(d: &Document) -> usize {
    match d.color.mode {
        color::Mode::Gray | color::Mode::Duotone => 1,
        color::Mode::Rgb | color::Mode::Lab => 3,
        color::Mode::Cmyk => 4,
        color::Mode::Multichannel => 0,
    }
}
/// Ein Kanal als Graubild. Bei Druckauszügen heißt Schwarz volle Farbe.
pub fn plate(b: &PixelBuf, ch: usize) -> PixelBuf {
    let mut o = PixelBuf::new(b.w, b.h);
    o.rows(|y, r| {
        for x in 0..r.len() {
            let (x0, y0) = (x as i32, y as i32);
            let p = b.px(x0, y0);
            let v = if ch == 3 { b.black(x0, y0) } else { p[ch.min(2)] };
            r.put(x, [v, v, v, p[3]]);
        }
    });
    o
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
    /// Dokument und Ebene, deren Smartobjekt-Inhalt hier bearbeitet wird.
    pub parent: Option<(u64, LayerId)>,
    /// Foto aus dem Fotobereich, neben das beim Speichern die geänderte Fassung kommt.
    pub photo: Option<crate::photos::Origin>,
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
    picked_veil: Option<[u8; 3]>,
    veil_key: Option<([u8; 3], u64, usize)>,
    /// Teilpfad des Kurvenstifts und welche seiner Punkte rund sind.
    pub curve: (usize, Vec<bool>),
    pub path_work: Vec<SubPath>,
    /// Wird der letzte Teilpfad noch gezeichnet?
    pub pen_open: bool,
    pub pen_sel: Option<(usize, usize)>,
    pub path_home: crate::forms::PathHome,
    /// Der Arbeitspfad, solange ein anderer Pfad bearbeitet wird.
    pub path_spare: Vec<SubPath>,
    pub notes: Vec<Note>,
    /// Benannte Zustände, die auch bleiben, wenn das Protokoll überläuft.
    pub snaps: Vec<(String, Document)>,
    pub snap_seq: usize,
    ants: Option<(Arc<Mask>, Vec<[[i32; 2]; 2]>)>,
    thumbs: HashMap<(LayerId, bool), Thumb>,
    /// Schritt für den Protokollpinsel.
    pub brush_source: usize,
    /// Farbproof: Zielprofil und Umrechnung, dazu ob er an ist und ob er Unerreichbares markiert.
    pub proof_for: (Arc<Profile>, Intent),
    pub proofing: bool,
    pub gamut: bool,
    /// Helligkeit der Anzeige bei 32 Bit, in Blendenstufen.
    pub exposure: f32,
    /// Simulierte Farbfehlsichtigkeit.
    pub vision: Vision,
    /// Mustervorschau: das Bild nach allen Seiten wiederholt.
    pub repeat: bool,
    /// Rohdaten der geöffneten Kameradatei, solange das Bild offen ist.
    pub raw: Option<crate::photo::Raw>,
    /// Fläche aus „Fluchtpunkt“, auf der auch Stempel und Reparaturpinsel arbeiten können.
    pub plane: Option<[[f32; 2]; 4]>,
}

impl Doc {
    pub fn new(mut doc: Document, title: String, path: Option<PathBuf>, first: &str, steps: usize) -> Self {
        doc.settle();
        let mut hist = History::new(first, doc.clone());
        hist.max_steps = steps;
        let saved = path.is_some().then_some(0);
        Self {
            uid: pixelflop_core::document::new_id(),
            doc,
            hist,
            path,
            parent: None,
            photo: None,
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
            picked_veil: None,
            veil_key: None,
            curve: Default::default(),
            path_work: vec![],
            pen_open: false,
            pen_sel: None,
            path_home: Default::default(),
            path_spare: vec![],
            notes: vec![],
            snaps: vec![],
            snap_seq: 0,
            ants: None,
            thumbs: HashMap::new(),
            brush_source: 0,
            proof_for: (color::coated(), Intent::Relative),
            proofing: false,
            gamut: false,
            exposure: 0.0,
            vision: Vision::Normal,
            repeat: false,
            raw: None,
            plane: None,
        }
    }
    pub fn proof(&self) -> Proof {
        Proof { target: self.proofing.then(|| self.proof_for.0.clone()), intent: self.proof_for.1, gamut: self.gamut, exposure: self.exposure, vision: self.vision, screen: None }
    }
    /// Wird gerade ein Graubild statt der Ebene bemalt?
    pub fn grey(&self) -> Option<Grey> {
        match self.target {
            _ if self.quick => Some(Grey::Quick),
            Target::Mask if self.doc.active_layer().is_some_and(|l| l.mask.is_some()) => Some(Grey::Mask),
            Target::Channel(i) if i < self.doc.channels.len() => Some(Grey::Channel(i)),
            _ => None,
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
        let r = r.expand(pixelflop_core::near::reach(self.shown()));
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
        self.doc.settle();
        self.sync_frames();
        self.hist.push(name, &self.doc);
        self.after_change();
    }
    pub fn commit_merged(&mut self, name: &str) {
        self.doc.settle();
        self.sync_frames();
        self.hist.push_merged(name, &self.doc);
        // Der zusammengefasste Schritt kann der gespeicherte gewesen sein; seine Kennung ist neu.
        self.after_change();
    }
    pub fn goto(&mut self, i: usize) {
        let inks = std::mem::take(&mut self.doc.color.inks);
        self.doc = self.hist.goto(i);
        if self.doc.color.is_cmyk() {
            // Einmal gewählte Druckfarben bleiben auch nach dem Rückgängigmachen bekannt.
            for i in inks {
                if !self.doc.color.inks.iter().any(|o| o.0 == i.0) {
                    self.doc.color.inks.push(i);
                }
            }
        }
        self.preview = None;
        self.after_change();
        self.touch_all();
    }
    /// Hält Ziel und Ansicht gültig, wenn Ebenen verschwinden oder wechseln.
    pub fn after_change(&mut self) {
        self.thumbs.clear();
        let has_mask = self.doc.active_layer().is_some_and(|l| l.mask.is_some());
        let gone = match self.target {
            Target::Pixels => false,
            Target::Mask => !has_mask,
            Target::Channel(i) => i >= self.doc.channels.len(),
        };
        if gone {
            self.target = Target::Pixels;
        }
        let ok = match self.show {
            Show::Mask(id) => self.doc.layer(id).is_some_and(|l| l.mask.is_some()),
            Show::Alpha(i) => i < self.doc.channels.len(),
            Show::Color(c) => c < plates(&self.doc),
            Show::Image => true,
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
        if !self.pen_open {
            self.path_reload();
        }
    }
    /// Holt den bearbeiteten Pfad frisch aus dem Dokument, etwa nach dem Rückgängigmachen.
    pub fn path_reload(&mut self) {
        use crate::forms::PathHome as H;
        let new = match self.path_home {
            H::Work => return,
            H::Saved(i) => self.doc.paths.get(i).map(|p| p.subs.clone()),
            H::Shape(id) => self.doc.layer(id).and_then(|l| if let LayerKind::Shape(s) = &l.kind { Some(s.doc_subs()) } else { None }),
            H::Mask(id) => self.doc.layer(id).and_then(|l| l.vector.as_ref()).map(|v| v.path.clone()),
        };
        match new {
            Some(p) => {
                if p != self.path_work {
                    self.path_work = p;
                    self.pen_sel = None;
                }
            }
            None => self.leave_path(),
        }
    }
    /// Zurück zum Arbeitspfad.
    pub fn leave_path(&mut self) {
        if self.path_home != crate::forms::PathHome::Work {
            self.path_home = crate::forms::PathHome::Work;
            self.path_work = std::mem::take(&mut self.path_spare);
        }
        self.pen_open = false;
        self.pen_sel = None;
    }
    pub fn select_layer(&mut self, id: LayerId) {
        if let Some(l) = self.doc.layer(id).filter(|_| self.doc.active != id) {
            crate::actions::note(crate::actions::Step::Layer(l.name.clone()));
        }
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
        let mut out = l.pixels.like(tw as u32, th as u32);
        for y in 0..th {
            for x in 0..tw {
                let (dx, dy) = (((x as f32 + 0.5) / k) as i32, ((y as f32 + 0.5) / k) as i32);
                if let (Some(m), true) = (&l.mask, mask) {
                    let v = m.at(dx, dy);
                    out.set(x as i32, y as i32, [v, v, v, 255]);
                } else {
                    let (sx, sy) = (dx - l.x, dy - l.y);
                    out.put(x as i32, y as i32, l.pixels.px(sx, sy));
                    if let (Some(k), Some(s)) = (&mut out.k, &l.pixels.k) {
                        k.put(x as i32, y as i32, s.px(sx, sy));
                    }
                }
            }
        }
        // Text und Formen liegen außerhalb von RGB-Dokumenten schon in sRGB vor.
        let setup = &self.shown().color;
        if !mask && setup.is_cmyk() == out.k.is_some() && setup.is_lab() == out.lab && !(setup.is_gray() && !l.is_raster()) {
            out = color::to_screen(out, setup, &Proof::default());
        }
        let img = ColorImage::from_rgba_unmultiplied([tw, th], &out.data);
        let tex = ctx.load_texture("thumb", img, TextureOptions::LINEAR);
        let tid = tex.id();
        self.thumbs.insert((id, mask), Thumb { key, tex });
        Some(tid)
    }

    fn veil(&self) -> Veil {
        match self.picked_veil {
            _ if self.quick => Veil::Rest,
            Some(c) => Veil::Picked(c),
            None => Veil::None,
        }
    }
    /// Legt die Farbe des Auswahlpinsels über das Ausgewählte oder nimmt sie weg.
    pub fn show_veil(&mut self, c: Option<[u8; 3]>) {
        let key = c.map(|c| (c, self.hist.current().id, self.shown().selection.as_ref().map_or(0, |s| Arc::as_ptr(s) as usize)));
        if key != self.veil_key {
            (self.veil_key, self.picked_veil) = (key, c);
            self.retexture();
        }
    }
    fn look<'a>(doc: &'a Document, comp: &'a Compositor, show: Show, veil: Veil, proof: Proof) -> Look<'a> {
        Look { doc, comp, show, veil, proof }
    }
    /// Verkleinertes Gesamtbild für den Navigator. Große Bilder entstehen über mehrere Durchgänge.
    pub fn overview(&mut self, ctx: &Context) -> Option<TextureId> {
        let proof = self.proof();
        let doc = self.preview.as_ref().unwrap_or(&self.doc);
        self.tiles.fit(doc.width, doc.height);
        let level = (doc.width.max(doc.height) as f32 / 500.0).log2().ceil().max(0.0) as u32;
        let opts = TextureOptions::LINEAR;
        let mut t = self.tiles.over.take().unwrap_or_else(|| Tile::new(ctx, doc.rect(), level, opts));
        let look = Self::look(doc, &self.comp, self.show, self.veil(), proof);
        if !self.tiles.fill(&mut t, &look, [0; 2], opts, &mut Budget::new(6)) {
            ctx.request_repaint();
        }
        let id = t.tex.id();
        self.tiles.over = Some(t);
        Some(id)
    }

    /// Zeichnet das Bild. `to_screen` bildet Dokumentpunkte auf Bildschirmpunkte ab.
    /// `slot` unterscheidet mehrere Fenster desselben Bildes. Gibt zurück, ob noch Kacheln fehlen.
    pub fn paint(&mut self, p: &Painter, to_screen: &dyn Fn([f32; 2]) -> Pos2, visible: IRect, zoom: f32, slot: usize) -> bool {
        let proof = self.proof();
        let doc = self.preview.as_ref().unwrap_or(&self.doc);
        self.tiles.fit(doc.width, doc.height);
        let full = doc.rect();
        let view = visible;
        let visible = if self.repeat && full.intersect(&visible) != visible { full } else { visible.intersect(&full) };
        let level = if zoom >= 1.0 { 0 } else { (1.0 / zoom).log2().floor().clamp(0.0, 8.0) as u32 };
        let near = zoom >= 2.0;
        let own: Level = (level, near);
        let s = TILE << level;
        let opts = TextureOptions { magnification: if near { TextureFilter::Nearest } else { TextureFilter::Linear }, minification: TextureFilter::Linear, ..Default::default() };
        let mut pending = false;
        if !visible.is_empty() {
            let mut time = Budget::new(22);
            let look = Self::look(doc, &self.comp, self.show, self.veil(), proof);
            // Erst die Mitte, dann nach außen.
            let mut want: Vec<(i32, i32)> = (visible.y0 / s..=(visible.y1 - 1) / s).flat_map(|y| (visible.x0 / s..=(visible.x1 - 1) / s).map(move |x| (x, y))).collect();
            let (cx, cy) = ((visible.x0 + visible.x1) / 2, (visible.y0 + visible.y1) / 2);
            want.sort_by_key(|(x, y)| (x * s + s / 2 - cx).abs().max((y * s + s / 2 - cy).abs()));
            for (x, y) in want {
                if self.tiles.tex.get(&(own, x, y)).is_some_and(Tile::fresh) {
                    continue;
                }
                let r = IRect::new(x * s, y * s, (x + 1) * s, (y + 1) * s).intersect(&full);
                let mut t = self.tiles.tex.remove(&(own, x, y)).unwrap_or_else(|| Tile::new(p.ctx(), r, level, opts));
                let done = self.tiles.fill(&mut t, &look, [cx, cy], opts, &mut time);
                self.tiles.tex.insert((own, x, y), t);
                if !done {
                    pending = true;
                    break;
                }
            }
        }
        if !pending {
            self.tiles.levels.insert(slot, own);
            // Unsichtbare Kacheln freigeben, sobald es viele werden.
            let far = visible.expand(s);
            let crowded = self.tiles.tex.len() > 96;
            let levels: Vec<Level> = self.tiles.levels.values().copied().collect();
            self.tiles.tex.retain(|(l, x, y), _| levels.contains(l) && (!crowded || *l != own || !IRect::new(x * s, y * s, (x + 1) * s, (y + 1) * s).intersect(&far).is_empty()));
        }
        // In der Mustervorschau liegt dasselbe Bild auf allen Plätzen, die zu sehen sind.
        let (w, h) = (full.x1, full.y1);
        let mut places = vec![[0, 0]];
        if self.repeat && view != visible {
            let span = |a: i32, b: i32, n: i32| a.div_euclid(n)..=(b - 1).div_euclid(n);
            places = span(view.y0, view.y1, h).flat_map(|y| span(view.x0, view.x1, w).map(move |x| [x * w, y * h])).take(2500).collect();
        }
        // Bis alles fertig ist, liegt die vorige Zoomstufe darunter.
        let before = self.tiles.levels.get(&slot).copied().unwrap_or(own);
        let clip = p.clip_rect();
        for pass in [before, own] {
            for ((l, x, y), t) in &self.tiles.tex {
                if *l != pass {
                    continue;
                }
                let s = TILE << l.0;
                let r = IRect::new(x * s, y * s, (x + 1) * s, (y + 1) * s).intersect(&full);
                let f = (1 << l.0) as f32;
                let [tw, th] = t.tex.resolution();
                let (u, v) = (r.w() as f32 / f / tw as f32, r.h() as f32 / f / th as f32);
                let mut m = Mesh::with_texture(t.tex.id());
                for [ox, oy] in &places {
                    let r = r.translate(*ox, *oy);
                    let q = [[r.x0, r.y0], [r.x1, r.y0], [r.x1, r.y1], [r.x0, r.y1]].map(|c| to_screen([c[0] as f32, c[1] as f32]));
                    if !Rect::from_points(&q).intersects(clip) {
                        continue;
                    }
                    let i = m.vertices.len() as u32;
                    for (pos, uv) in q.into_iter().zip([[0.0, 0.0], [u, 0.0], [u, v], [0.0, v]]) {
                        m.vertices.push(epaint::Vertex { pos, uv: pos2(uv[0], uv[1]), color: Color32::WHITE });
                    }
                    m.add_triangle(i, i + 1, i + 2);
                    m.add_triangle(i, i + 2, i + 3);
                }
                if !m.is_empty() {
                    p.add(m);
                }
            }
            if before == own {
                break;
            }
        }
        pending
    }
}

/// Kanalansicht und rote Maskenüberdeckung.
fn overlay(b: &mut PixelBuf, r: IRect, level: u32, doc: &Document, show: Show, veil: Veil) {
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
        Show::Image | Show::Color(_) => {}
        Show::Alpha(i) => {
            if let Some(c) = doc.channels.get(i) {
                let flip = if c.spot.is_some() { 255 } else { 0 };
                grey(&|x, y| c.data.get(x, y) ^ flip);
            }
        }
        Show::Mask(id) => {
            if let Some(m) = doc.layer(id).and_then(|l| l.mask.as_ref()) {
                grey(&|x, y| m.at(x, y));
            }
        }
    }
    let (flip, color) = match veil {
        Veil::None => return,
        Veil::Rest => (255, [240, 40, 60]),
        Veil::Picked(c) => (0, c),
    };
    if let Some(s) = &doc.selection {
        tint(b, color, |i| {
            let (x, y) = at(i, w);
            s.get(x.min(r.x1 - 1), y.min(r.y1 - 1)) ^ flip
        });
    }
}
fn tint(b: &mut PixelBuf, color: [u8; 3], cover: impl Fn(usize) -> u8) {
    for (i, p) in b.data.chunks_exact_mut(4).enumerate() {
        let k = cover(i) as u32 * 128 / 255;
        for (c, t) in color.into_iter().enumerate() {
            p[c] = ((p[c] as u32 * (255 - k) + t as u32 * k) / 255) as u8;
        }
        p[3] = p[3].max(k as u8);
    }
}

/// Auswahl mit der ganzen Fläche, falls keine besteht.
pub fn full_mask(d: &Document) -> Mask {
    d.selection.as_deref().cloned().unwrap_or_else(|| Mask::new(d.width, d.height, 255))
}
