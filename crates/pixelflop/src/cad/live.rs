//! Gerendertes Bild direkt in der Ansicht. Es wird im Hintergrund belichtet, solange der Blick stillsteht, und beginnt
//! bei jeder Bewegung grob von vorn.

use super::beam::{Beam, Kept, Studio};
use super::studio::{pano, photo};
use super::CadDoc;
use crate::lang::t;
use eframe::egui::*;
use pixelflop_cad::trace::{Film, Job, Part, Shot, Tree};
use pixelflop_cad::view::Camera;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// Auftrag an den Hintergrund.
struct Order {
    n: u64,
    parts: Arc<Vec<Part>>,
    cam: Camera,
    shot: Shot,
    /// Nach so vielen Strahlen kommt jeweils ein Bild.
    steps: Vec<usize>,
    beam: Option<Arc<Beam>>,
}
struct Ready {
    n: u64,
    image: ColorImage,
    rays: usize,
    fast: bool,
    last: bool,
}
/// Alles, wovon das Bild abhängt.
#[derive(Clone, PartialEq)]
struct Key {
    cam: Camera,
    size: [usize; 2],
    shot: Shot,
    rough: bool,
}
pub struct Live {
    tx: Sender<Order>,
    rx: Receiver<Ready>,
    /// Zählt Aufträge; ältere brechen ab.
    turn: Arc<AtomicU64>,
    seen: Option<Key>,
    /// Stand des Modells, zu dem `parts` gehört.
    at: Option<(u64, u64)>,
    parts: Arc<Vec<Part>>,
    /// Ein grobes Bild ist noch in Arbeit.
    busy: bool,
    moved: Option<Instant>,
    pub tex: Option<TextureHandle>,
    pub rays: usize,
    pub goal: usize,
    pub fast: bool,
}
impl Drop for Live {
    fn drop(&mut self) {
        self.turn.fetch_add(1, Ordering::Relaxed);
    }
}

/// Arbeitet Aufträge ab, bis die Ansicht verschwindet. Kommt inzwischen ein neuer, zählt nur der.
fn work(rx: &Receiver<Order>, tx: &Sender<Ready>, turn: &AtomicU64, ctx: &Context) {
    let mut last: Option<(Arc<Vec<Part>>, Arc<Tree>, Kept)> = None;
    let (mut sky, mut wall) = (None, None);
    while let Ok(mut o) = rx.recv() {
        while let Ok(x) = rx.try_recv() {
            o = x;
        }
        // Aus der Datei kommen Umgebungsbild und Foto nur als Pfad.
        if let (Some(p), None) = (&o.shot.pano, &o.shot.sky) {
            if sky.as_ref().is_none_or(|(q, _)| q != p) {
                sky = Some((p.clone(), pano(p).ok().map(Arc::new)));
            }
            o.shot.sky = sky.as_ref().and_then(|s| s.1.clone());
        }
        if let (Some(p), None) = (&o.shot.scene.photo, &o.shot.scene.image) {
            if wall.as_ref().is_none_or(|(q, _)| q != p) {
                wall = Some((p.clone(), photo(p).ok().map(Arc::new)));
            }
            o.shot.scene.image = wall.as_ref().and_then(|s| s.1.clone());
        }
        if last.as_ref().is_none_or(|l| !Arc::ptr_eq(&l.0, &o.parts)) {
            last = Some((o.parts.clone(), Job::tree(&o.parts), None));
        }
        let Some((parts, tree, kept)) = &mut last else { continue };
        let go = |_| turn.load(Ordering::Relaxed) == o.n;
        let mut s = Studio::on(o.beam.as_deref(), tree.clone(), kept, parts, &o.cam, &o.shot);
        let [w, h] = s.job.size();
        let mut film = Film::new(w, h, false);
        for (i, rays) in o.steps.iter().enumerate() {
            let more = rays - film.rays;
            if !s.expose(&mut film, more, &go) {
                break;
            }
            let image = ColorImage::from_rgba_unmultiplied([w, h], &s.job.develop(&film));
            if tx.send(Ready { n: o.n, image, rays: film.rays, fast: s.fast(), last: i + 1 == o.steps.len() }).is_err() {
                return;
            }
            ctx.request_repaint();
        }
        if !s.fast() {
            *kept = None;
        }
    }
}

impl Live {
    pub fn new(ctx: &Context) -> Live {
        let ((tx, orders), (ready, rx)) = (channel(), channel());
        let turn = Arc::new(AtomicU64::new(0));
        let (t, c) = (turn.clone(), ctx.clone());
        std::thread::spawn(move || work(&orders, &ready, &t, &c));
        Live { tx, rx, turn, seen: None, at: None, parts: Default::default(), busy: false, moved: None, tex: None, rays: 0, goal: 0, fast: false }
    }
    /// Holt fertige Bilder ab und bestellt ein neues, wenn sich etwas geändert hat. `size` zählt in Bildpunkten des Schirms.
    pub fn look(&mut self, d: &CadDoc, beam: Option<&Arc<Beam>>, mut shot: Shot, cam: Camera, size: [usize; 2], ctx: &Context) {
        while let Ok(r) = self.rx.try_recv() {
            if r.n != self.turn.load(Ordering::Relaxed) {
                continue;
            }
            match &mut self.tex {
                Some(t) => t.set(r.image, TextureOptions::LINEAR),
                None => self.tex = Some(ctx.load_texture("live", r.image, TextureOptions::LINEAR)),
            }
            (self.rays, self.fast) = (r.rays, r.fast);
            self.busy &= !r.last;
        }
        let at = (d.rev, d.flux);
        let fresh = self.at != Some(at);
        // Ohne Grafikkarte reicht die halbe Auflösung, sonst dauert jedes Bild zu lang.
        let beam = beam.filter(|b| b.alive());
        let k = if beam.is_some() && shot.scene.place.is_none() { 1.0 } else { f64::from(ctx.pixels_per_point().max(1.0)).recip() };
        let goal = shot.rays.clamp(48, 300);
        (shot.w, shot.h, shot.rays) = (0, 0, 0);
        let mut key = Key { cam, size, shot, rough: false };
        if self.seen.as_ref().is_some_and(|s| s.cam != cam || s.size != size) {
            self.moved = Some(Instant::now());
        }
        let wait = Duration::from_millis(160);
        if fresh && self.at.is_some() {
            self.moved = Some(Instant::now());
        }
        if let Some(m) = self.moved {
            if m.elapsed() < wait {
                key.rough = true;
                ctx.request_repaint_after(wait / 4);
            } else {
                self.moved = None;
            }
        }
        // Beim Drehen kommt erst das begonnene Bild zu Ende, sonst wäre keines zu sehen.
        let still = Key { rough: false, ..key.clone() };
        let same = self.seen.as_ref().is_some_and(|s| Key { rough: false, ..s.clone() } == still && (!s.rough || key.rough));
        if !fresh && same || key.rough && self.busy {
            return;
        }
        if fresh {
            (self.parts, self.at) = (Arc::new(d.render_parts()), Some(at));
        }
        let k = if key.rough { k * 0.5 } else { k };
        let steps = if key.rough { vec![3] } else { (2..).map(|i| 4 * ((1 << (i - 1)) - 1)).take_while(|n| *n < goal).chain([goal]).collect() };
        let shot = Shot { w: ((size[0] as f64 * k) as usize).max(1), h: ((size[1] as f64 * k) as usize).max(1), ..key.shot.clone() };
        let n = self.turn.fetch_add(1, Ordering::Relaxed) + 1;
        (self.busy, self.goal) = (key.rough, goal);
        if !key.rough {
            self.rays = 0;
        }
        self.seen = Some(key);
        let _ = self.tx.send(Order { n, parts: self.parts.clone(), cam, shot, steps, beam: beam.cloned() });
    }
    /// Stand in Worten.
    pub fn state(&self) -> String {
        let by = if self.fast { t("Grafikkarte", "graphics card") } else { t("Prozessor", "processor") };
        if self.rays >= self.goal && self.goal > 0 { format!("{} · {by}", t("Fertig gerendert", "Fully rendered")) } else { format!("{} {} / {} · {by}", t("Gerendert:", "Rendered:"), self.rays, self.goal) }
    }
}
