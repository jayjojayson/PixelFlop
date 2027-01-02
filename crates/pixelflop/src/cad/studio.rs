//! Rendern: Fenster mit Vorschau, Kamera, Licht und Umgebung, dazu Filme mit Drehteller und Kamerafahrt.

use super::beam::{self, Beam, Studio};
use super::assembly::{FilmAsk, film_make};
use super::{CadDoc, cad_stem};
use crate::app::App;
use crate::bridge::Stop;
use crate::dialogs::{End, field, footer};
use crate::icons::Icon;
use crate::lang::{de, loc, msg, t};
use crate::mouse::{self, Job};
use crate::theme::tk;
use crate::widgets::{choice, color3_button, hint, icon_button, section, slider, slider_log};
use eframe::egui::*;
use pixelflop_cad::extra::Saved;
use pixelflop_cad::light::{Form, Lamp, Lens, NORMAL, Pano};
use pixelflop_cad::math::{V3, mad};
use pixelflop_cad::ride;
use pixelflop_cad::scene::{Photo, Place};
use pixelflop_cad::trace::{Env, Film, Job as Exposure, Part, Plates, Shot, Tree};
use pixelflop_cad::view::Camera;
use pixelflop_cad::skin::Finish;
use pixelflop_cad::refs::BodyId;
use pixelflop_core::buffer::{Mask, PixelBuf};
use pixelflop_core::color::decode_srgb;
use pixelflop_core::blend::BlendMode;
use pixelflop_core::document::{Channel, Document, Layer};
use pixelflop_core::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

/// Was sich in einem Film bewegt.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Ride {
    /// Nur die Bewegungsstudie.
    #[default]
    Study,
    /// Das Modell dreht sich einmal um sich selbst.
    Turn,
    /// Die Kamera kreist um das feststehende Modell.
    Orbit,
    /// Die Kamera fährt an den gespeicherten Ansichten entlang.
    Flight,
}

/// Laufende Berechnung, zum Anzeigen und Abbrechen.
#[derive(Clone, Default)]
pub struct Work {
    pub name: String,
    pub stop: Stop,
    /// Fertiger Anteil in Promille.
    part: Arc<AtomicU32>,
}
impl Work {
    pub fn new(name: &str) -> Work {
        Work { name: name.into(), ..Default::default() }
    }
    /// Meldet den Stand; `false` heißt aufhören.
    pub fn go(&self, part: f32) -> bool {
        self.part.fetch_max((part * 1000.0) as u32, Ordering::Relaxed);
        !self.stop.on()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Picture,
    Camera,
    Light,
    Around,
    Film,
}

/// Alles, wovon die Vorschau abhängt.
#[derive(Clone, PartialEq)]
struct Key {
    shot: Shot,
    cam: Option<usize>,
    look: Option<Camera>,
    /// Grobes Bild, solange der Blick gezogen wird.
    rough: bool,
    film: Option<(Ride, [bool; 3], Vec<usize>, u32, u64)>,
}
struct Small {
    turn: u64,
    w: usize,
    h: usize,
    px: Vec<u8>,
    cam: Camera,
    lens: Lens,
    /// Strahlen je Sekunde; ein grobes Bild misst sie nicht.
    speed: Option<f64>,
    last: bool,
}
/// Fenster zum Rendern mit einer kleinen Vorschau, die im Hintergrund nachkommt.
pub struct RenderAsk {
    pub shot: Shot,
    pub page: Page,
    /// Gespeicherte Ansicht als Kamera, sonst der Blick im Fenster.
    pub cam: Option<usize>,
    /// In der Vorschau gezogener Blick; gilt, wenn keine gespeicherte Ansicht gewählt ist.
    pub look: Option<Camera>,
    /// Kamerafahrt: Die Vorschau zeigt den Blick selbst statt einer Stelle der Fahrt.
    pub still: bool,
    /// Gespeicherte Ansicht, von der aus der Blick verändert wurde.
    from: Option<usize>,
    /// Letzte Bewegung im Bild, danach wird es wieder fein.
    moved: Option<Instant>,
    /// Ein grobes Bild ist noch in Arbeit.
    rough: bool,
    /// Ergebnis in Ebenen aufteilen.
    pub layers: bool,
    pub film: FilmAsk,
    /// Gezeigte Stelle des Films, 0 bis 1.
    pub at: f32,
    lamp: usize,
    seen: Option<Key>,
    tex: Option<TextureHandle>,
    view: Option<(Camera, Lens)>,
    /// Zählt Aufträge; ältere brechen ab.
    turn: Arc<AtomicU64>,
    tx: Sender<Small>,
    rx: Receiver<Small>,
    sky_tx: Sender<(PathBuf, Result<Pano, String>)>,
    sky_rx: Receiver<(PathBuf, Result<Pano, String>)>,
    loading: bool,
    photo_tx: Sender<(PathBuf, Result<Photo, String>)>,
    photo_rx: Receiver<(PathBuf, Result<Photo, String>)>,
    fetching: bool,
    /// Sonne und Hintergrund, bevor ein eigenes Umgebungsbild kam.
    before: Option<(f32, Option<[u8; 3]>)>,
}
impl RenderAsk {
    pub fn new(shot: Shot) -> Self {
        let ((tx, rx), (sky_tx, sky_rx), (photo_tx, photo_rx)) = (channel(), channel(), channel());
        let film = FilmAsk { way: Ride::Turn, lit: true, ..Default::default() };
        RenderAsk { shot, page: Page::Picture, cam: None, look: None, still: false, from: None, moved: None, rough: false, layers: false, film, at: 0.0, lamp: 0, seen: None, tex: None, view: None, turn: Default::default(), tx, rx, sky_tx, sky_rx, loading: false, photo_tx, photo_rx, fetching: false, before: None }
    }
    fn key(&self) -> Key {
        let f = &self.film;
        let film = self.rolling().then(|| (f.way, [f.left, f.moves, f.round], f.skip.clone(), (self.at * 1000.0) as u32, f.secs.to_bits()));
        Key { shot: self.shot.clone(), cam: self.cam, look: self.look, rough: self.moved.is_some(), film }
    }
    /// Zeigt die Vorschau eine Stelle des Films?
    fn rolling(&self) -> bool {
        self.page == Page::Film && !(self.film.way == Ride::Flight && self.still)
    }
    /// Zeigt eine gespeicherte Ansicht mit ihrem Objektiv.
    fn go(&mut self, i: usize, v: &Saved) {
        (self.cam, self.from, self.still) = (Some(i), None, true);
        if let Some(l) = v.lens {
            self.shot.lens = l;
        }
    }
    /// Stationen der Kamerafahrt.
    fn stops<'a>(&self, views: &'a [Saved]) -> Vec<&'a Saved> {
        views.iter().enumerate().filter(|(i, _)| !self.film.skip.contains(i)).map(|(_, v)| v).collect()
    }
    fn load(&mut self, p: PathBuf, ctx: &Context) {
        self.loading = true;
        let (tx, ctx) = (self.sky_tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = pano(&p);
            let _ = tx.send((p, r));
            ctx.request_repaint();
        });
    }
    fn load_photo(&mut self, p: PathBuf, ctx: &Context) {
        self.fetching = true;
        let (tx, ctx) = (self.photo_tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = photo(&p);
            let _ = tx.send((p, r));
            ctx.request_repaint();
        });
    }
    /// Zurück zu einer fertigen Umgebung.
    fn plain(&mut self) {
        (self.shot.pano, self.shot.sky) = (None, None);
        if let Some((power, back)) = self.before.take() {
            (self.shot.power, self.shot.back) = (power, back);
        }
    }
}
/// Bildarten, die ein Rundumbild enthalten können.
const SKIES: [&str; 7] = ["hdr", "exr", "jpg", "jpeg", "png", "tif", "tiff"];
const PHOTOS: [&str; 8] = ["jpg", "jpeg", "png", "webp", "tif", "tiff", "hdr", "exr"];
/// Bild in linearen Farben.
fn pixels(p: &Path) -> Result<(usize, usize, Vec<[f32; 3]>), String> {
    let bad = |e: io::Error| msg(e.message(de())).to_string();
    let b = std::fs::read(p).map_err(|e| bad(io::Error::Io(e)))?;
    let r = io::flat::decode_pixels(&b, &io::extension(p)).map_err(bad)?.pixels;
    let px = (0..r.w as usize * r.h as usize).map(|i| { let c = r.at(i * 4); [c[0], c[1], c[2]].map(|v| decode_srgb((v / 255.0).max(0.0))) }).collect();
    Ok((r.w as usize, r.h as usize, px))
}
/// Liest ein Foto, vor dem das Modell stehen soll.
pub fn photo(p: &Path) -> Result<Photo, String> {
    pixels(p).map(|(w, h, px)| Photo { w, h, px })
}
/// Liest ein Rundumbild.
pub fn pano(p: &Path) -> Result<Pano, String> {
    let (w, h, px) = pixels(p)?;
    Pano::new(w, h, px).ok_or_else(|| t("Das Bild taugt nicht als Umgebung.", "The image cannot be used as an environment.").into())
}

impl CadDoc {
    /// Alles Sichtbare mit seiner Oberfläche, fertig zum Rendern.
    pub fn render_parts(&self) -> Vec<Part> {
        let mut k = tk();
        k.dark = false;
        let st = self.here();
        let s = super::view::scene(self, &st, &k, false);
        let ids: Vec<BodyId> = st.bodies.iter().map(|b| b.id).filter(|b| !self.hidden(*b)).collect();
        s.items.into_iter().zip(ids).map(|(mut item, b)| { item.ghost = false; Part { item, finish: Finish::of(self.look(b)) } }).collect()
    }
    /// Namen dazu, in derselben Reihenfolge.
    pub fn part_names(&self) -> Vec<String> {
        self.here().bodies.iter().map(|b| b.id).filter(|b| !self.hidden(*b)).map(|b| self.body_name(b)).collect()
    }
    /// Kamera so, dass der gezeigte Ausschnitt ins Bild passt.
    fn shot_cam(&self, mut c: Camera, [w, h]: [usize; 2], r: Option<Rect>) -> Camera {
        if let Some(r) = r {
            let (a, b) = (r.width() as f64 / r.height().max(1.0) as f64, w as f64 / h.max(1) as f64);
            if b < a {
                // Schmaler als das Fenster: Die Breite entscheidet, aber nur so weit, wie das Modell sie braucht.
                let mut f = c;
                f.fit(&self.extent(), b);
                c.span = c.span.max(f.span.min(c.span * a / b));
            }
        }
        c
    }
    /// Licht und Kamera, mit denen dieses Modell zuletzt gerendert wurde.
    pub fn last_shot(&self, last: &Shot) -> Shot {
        if let Some(s) = &self.shot {
            return s.clone();
        }
        if let Some(s) = &self.design.model.shot {
            return (**s).clone();
        }
        // Von einem anderen Modell passt alles, was sich nicht auf Punkte in ihm bezieht.
        let mut s = Shot { base: None, ..last.clone() };
        s.lens.focus = None;
        s.lamps.iter_mut().for_each(|l| l.aim = None);
        s
    }
    /// Hält Licht und Kamera im Modell fest.
    fn keep_shot(&mut self, s: &Shot) {
        let s = Shot { base: None, ..s.clone() };
        self.shot = Some(s.clone());
        let had = &self.design.model.shot;
        if had.as_deref() == Some(&s) || had.is_none() && s == Shot::default() {
            return;
        }
        self.design.tweak(t("Licht und Kamera", "Light and Camera"), |m| m.shot = Some(Box::new(s)));
        self.touch();
    }
}

/// Rendert in ein neues Dokument, mit den Namen der Körper in Ebenen aufgeteilt. `None` nach einem Abbruch.
pub fn picture(beam: Option<&Beam>, parts: &[Part], cam: &Camera, shot: &Shot, title: &str, names: Option<&[String]>, go: &(dyn Fn(f32) -> bool + Sync)) -> Option<Document> {
    let (w, h) = (shot.w as u32, shot.h as u32);
    let Some(names) = names else {
        let b = PixelBuf::from_raw(w, h, beam::render(beam, parts, cam, shot, go)?)?;
        return Some(Document::from_layers(w, h, 144.0, vec![Layer::raster(title, b, 0, 0)]));
    };
    let mut s = Studio::new(beam, parts, cam, shot);
    let bare = s.job.bare();
    let (rays, share) = (shot.rays.max(1), if bare.is_some() { 0.7 } else { 1.0 });
    let mut film = Film::new(shot.w, shot.h, true);
    if !s.expose(&mut film, rays, &|p| go(p * share)) {
        return None;
    }
    let empty = match &bare {
        Some(b) => {
            let mut film = Film::new(shot.w, shot.h, false);
            if !Exposure::new(&[], cam, b).expose(&mut film, rays, &|p| go(share + p * (1.0 - share))) {
                return None;
            }
            Some(film)
        }
        None => None,
    };
    layered(s.job.plates(&film, empty.as_ref()), w, h, names)
}
fn layered(p: Plates, w: u32, h: u32, names: &[String]) -> Option<Document> {
    let layer = |n: &str, px: Vec<u8>| PixelBuf::from_raw(w, h, px).map(|b| Layer::raster(n, b, 0, 0));
    let mut list = vec![];
    if let Some(b) = p.back {
        list.push(layer(t("Hintergrund", "Background"), b)?);
    }
    // Was es in diesem Bild nicht gibt, wird auch keine Ebene.
    let any = |px: &[u8]| px.chunks_exact(4).any(|p| p[3] > 0);
    for (n, px) in [(t("Schatten", "Shadow"), p.shadow), (t("Spiegelung", "Reflection"), p.mirror)] {
        if any(&px) {
            list.push(layer(n, px)?);
        }
    }
    let color = layer(t("Farbe", "Color"), p.color)?;
    let main = color.id;
    let mut shine = layer(t("Glanz", "Gloss"), p.shine)?;
    shine.blend = BlendMode::LinearDodge;
    let mut depth = layer(t("Tiefe", "Depth"), p.depth)?;
    depth.visible = false;
    list.extend([color, shine, depth]);
    let mut doc = Document::from_layers(w, h, 144.0, list);
    (doc.active, doc.selected) = (main, vec![main]);
    doc.channels = p.masks.into_iter().zip(names).filter(|(m, _)| m.iter().any(|v| *v > 0)).map(|(m, n)| Channel { name: n.clone(), spot: None, data: Arc::new(Mask { w, h, data: m.into() }) }).collect();
    Some(doc)
}

/// Bereitet einen Film vor: Kameras und Grenzen des Modells über die ganze Zeit.
pub struct Reel {
    pub cam: Camera,
    pub shot: Shot,
    stops: Vec<(Camera, Lens)>,
    pub count: usize,
}
impl Reel {
    pub fn new(d: &mut CadDoc, a: &FilmAsk, cam: Camera, shot: &Shot, rect: Option<Rect>) -> Reel {
        let views = d.design.model.views.clone();
        let stops = views.iter().enumerate().filter(|(i, _)| !a.skip.contains(i)).map(|(_, v)| (d.shot_cam(v.cam, a.size, rect), v.lens.unwrap_or(Lens { focus: None, ..shot.lens }))).collect();
        let count = (a.length(d) * a.fps as f64).round().max(1.0) as usize;
        // Boden und Licht sollen stillstehen, auch wenn sich Teile bewegen.
        let mut b = d.extent();
        if a.moving(d) {
            let round = d.design.model.asm.study.round();
            for i in 0..24 {
                a.pose(d, None, round * i as f64 / 24.0);
                b.join(&d.extent());
            }
        }
        Reel { cam, shot: Shot { w: a.size[0], h: a.size[1], rays: a.rays, base: Some(b), ..shot.clone() }, stops, count }
    }
    /// Kamera und Licht an einer Stelle des Films, 0 bis 1.
    pub fn at(&self, a: &FilmAsk, at: f64) -> (Camera, Shot) {
        match a.way {
            Ride::Study => (self.cam, self.shot.clone()),
            Ride::Turn | Ride::Orbit => {
                let mid = self.shot.base.unwrap_or_default();
                let mid = if mid.is_empty() { self.cam.target } else { mid.center() };
                let at = if a.left { -at } else { at };
                if a.way == Ride::Orbit { (ride::orbit(&self.cam, mid, at), self.shot.clone()) } else { ride::turn(&self.cam, &self.shot, mid, at) }
            }
            Ride::Flight => match ride::flight(&self.stops, a.round, at) {
                Some((c, lens)) => (c, Shot { lens, ..self.shot.clone() }),
                None => (self.cam, self.shot.clone()),
            },
        }
    }
    /// Stelle des Bildes `i`; ein Rundlauf zeigt den Anfang nicht zweimal.
    pub fn part(&self, a: &FilmAsk, i: usize) -> f64 {
        let open = a.way == Ride::Flight && !a.round;
        i as f64 / if open { self.count.max(2) - 1 } else { self.count } as f64
    }
}
/// Dauer in Worten, grob.
fn span(s: f64) -> String {
    let (n, w) = match s {
        ..90.0 => (s.max(1.0), t("etwa {} s", "about {} s")),
        ..5400.0 => (s / 60.0, t("etwa {} Min.", "about {} min")),
        _ => (s / 3600.0, t("etwa {} Std.", "about {} h")),
    };
    w.replace("{}", &format!("{:.0}", n.ceil()))
}

/// Erster freier Name für eine gemerkte Kamera.
fn cam_name(views: &[Saved]) -> String {
    (views.len() + 1..).map(|i| format!("{} {i}", t("Kamera", "Camera"))).find(|x| views.iter().all(|v| v.name != *x)).unwrap_or_default()
}
fn stage_help(ui: &mut Ui, r: &mut RenderAsk) {
    hint(ui, &format!("{} {}", t("Blick ändern –", "Change the view –"), mouse::help(mouse::Place::Model, false).replace('\n', " · ")));
    let flying = r.rolling() && r.film.way == Ride::Flight;
    if r.look.is_some() && r.cam.is_none() && !flying && ui.small_button(t("Blick zurücksetzen", "Reset View")).on_hover_text(t("Wieder der Blick aus dem Modellfenster", "Back to the view in the model window")).clicked() {
        (r.look, r.from) = (None, None);
    }
}

impl App {
    pub fn render_ui(&mut self, ui: &mut Ui, r: &mut RenderAsk) -> End {
        let ctx = ui.ctx().clone();
        while let Ok(s) = r.rx.try_recv() {
            if s.turn == r.turn.load(Ordering::Relaxed) {
                r.tex = Some(ctx.load_texture("render", ColorImage::from_rgba_unmultiplied([s.w, s.h], &s.px), TextureOptions::LINEAR));
                r.view = Some((s.cam, s.lens));
                r.rough &= !s.last;
                if let Some(s) = s.speed {
                    self.cad.speed = s;
                }
            }
        }
        while let Ok((p, x)) = r.sky_rx.try_recv() {
            r.loading = false;
            match x {
                Ok(x) => {
                    if r.shot.pano.as_ref() != Some(&p) && r.before.is_none() {
                        // Das Licht steckt jetzt im Bild, und zu sehen sein soll es auch.
                        r.before = Some((r.shot.power, r.shot.back));
                        (r.shot.power, r.shot.back) = (0.0, None);
                    }
                    (r.shot.pano, r.shot.sky) = (Some(p), Some(Arc::new(x)));
                }
                Err(e) => {
                    if r.shot.sky.is_none() {
                        r.shot.pano = None;
                    }
                    self.error(e);
                }
            }
        }
        if let (Some(p), None, false) = (&r.shot.pano, &r.shot.sky, r.loading) {
            let p = p.clone();
            r.load(p, &ctx);
        }
        while let Ok((p, x)) = r.photo_rx.try_recv() {
            r.fetching = false;
            let s = &mut r.shot.scene;
            match x {
                Ok(x) => (s.place, s.photo, s.image) = (None, Some(p), Some(Arc::new(x))),
                Err(e) => {
                    if s.image.is_none() {
                        s.photo = None;
                    }
                    self.error(e);
                }
            }
        }
        if let (Some(p), None, false) = (&r.shot.scene.photo, &r.shot.scene.image, r.fetching) {
            let p = p.clone();
            r.load_photo(p, &ctx);
        }
        self.render_look(r, &ctx);
        let views: Vec<Saved> = self.m().map(|d| d.design.model.views.clone()).unwrap_or_default();
        if r.cam.is_some_and(|i| i >= views.len()) {
            r.cam = None;
        }
        ui.horizontal(|ui| {
            for (p, n) in [(Page::Picture, t("Bild", "Image")), (Page::Camera, t("Kamera", "Camera")), (Page::Light, t("Licht", "Light")), (Page::Around, t("Umgebung", "Environment")), (Page::Film, t("Film", "Movie"))] {
                ui.selectable_value(&mut r.page, p, n);
            }
        });
        ui.add_space(6.0);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(400.0);
                self.render_stage(ui, r, &views);
            });
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ScrollArea::vertical().id_salt(("render", r.page as usize)).max_height(420.0).min_scrolled_height(420.0).auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_width(ui.available_width() - 12.0);
                    match r.page {
                        Page::Picture => self.page_picture(ui, r),
                        Page::Camera => self.page_camera(ui, r, &views),
                        Page::Light => page_light(ui, r),
                        Page::Around => self.page_around(ui, r),
                        Page::Film => self.page_film(ui, r, &views),
                    }
                });
            });
        });
        let film = r.page == Page::Film;
        let ok = !film || r.film.way != Ride::Flight || r.stops(self.m().map_or(&[], |d| &d.design.model.views)).len() > 1;
        if !ok {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| hint(ui, t("Zum Ausgeben fehlen noch Stationen für die Kamerafahrt.", "The camera flight still needs stops before you can export.")));
        }
        let end = footer(ui, if film { t("Film ausgeben …", "Export Movie…") } else { t("Rendern", "Render") }, ok && !r.loading && !r.fetching);
        if !matches!(end, End::Open) {
            // Die Vorschau hat ausgedient.
            r.turn.fetch_add(1, Ordering::Relaxed);
        }
        end
    }
    /// Blick, aus dem gerendert wird.
    fn render_cam(&self, r: &RenderAsk) -> Option<Camera> {
        let d = self.m()?;
        Some(r.cam.and_then(|i| d.design.model.views.get(i)).map_or(r.look.unwrap_or(d.goal.unwrap_or(d.cam)), |v| v.cam))
    }
    /// Merkt sich den Blick `cam` als Ansicht im Modell und wählt sie.
    fn keep_cam(&mut self, r: &mut RenderAsk, cam: Camera) {
        let lens = r.shot.lens;
        let Some(d) = self.mm() else { return };
        let n = d.design.model.views.len();
        let v = Saved { cam, lens: Some(lens), ..d.view_now(cam_name(&d.design.model.views)) };
        d.design.edit(t("Kamera merken", "Save Camera"), |m| m.views.push(v));
        d.touch();
        (r.cam, r.from, r.seen) = (Some(n), None, None);
    }
    fn drop_cam(&mut self, r: &mut RenderAsk, i: usize) {
        (r.cam, r.from, r.still, r.seen) = (None, None, false, None);
        r.film.skip.retain(|x| *x != i);
        r.film.skip.iter_mut().filter(|x| **x > i).for_each(|x| *x -= 1);
        if let Some(d) = self.mm() {
            d.design.edit(t("Kamera löschen", "Delete Camera"), |m| _ = (i < m.views.len()).then(|| m.views.remove(i)));
            d.sel.clear();
            d.touch();
        }
    }
    /// Blick in der Vorschau ziehen, mit derselben Mausbelegung wie im Modell.
    fn stage_move(&mut self, ui: &Ui, r: &mut RenderAsk, x: &Response, q: Rect, views: &[Saved]) {
        let mut delta = ui.input(|i| i.pointer.delta());
        let job = mouse::drag(ui, x, mouse::Place::Model, false, Some(Job::Box)).filter(|_| delta != Vec2::ZERO);
        let (turn, mut pan) = (job == Some(Job::Turn), job == Some(Job::Pan));
        let (mut f, by) = if x.contains_pointer() { mouse::wheel(ui, mouse::Place::Model) } else { (1.0, Vec2::ZERO) };
        if job == Some(Job::Zoom) {
            f *= mouse::pull(delta);
        }
        if by != Vec2::ZERO && job.is_none() {
            (delta, pan) = (by, true);
        }
        let f = f64::from(f);
        if turn || pan || (f - 1.0).abs() > 1e-4 {
            let flight = r.page == Page::Film && r.film.way == Ride::Flight;
            let mut c = self.render_cam(r);
            if flight && r.rolling() {
                // Es geht dort weiter, wo die Fahrt gerade ist.
                let list: Vec<_> = r.stops(views).iter().map(|v| (v.cam, v.lens.unwrap_or(r.shot.lens))).collect();
                c = ride::flight(&list, r.film.round, f64::from(r.at)).map(|(c, _)| c).or(c);
            }
            let Some(mut c) = c else { return };
            if turn {
                c.yaw -= f64::from(delta.x) * mouse::turn();
                c.pitch = (c.pitch + f64::from(delta.y) * mouse::turn()).clamp(-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2);
            }
            if pan {
                let ([a, b, _], s) = (c.axes(), c.span / f64::from(q.height().max(1.0)));
                c.target = mad(mad(c.target, a, -f64::from(delta.x) * s), b, f64::from(delta.y) * s);
            }
            c.span = (c.span / f).clamp(1e-3, 1e7);
            r.from = r.cam.take().or(r.from);
            (r.look, r.still, r.moved) = (Some(c), flight, Some(Instant::now()));
        }
        if let Some(m) = r.moved {
            let wait = std::time::Duration::from_millis(250);
            if m.elapsed() > wait && !x.dragged() {
                r.moved = None;
            }
            ui.ctx().request_repaint_after(wait / 4);
        }
    }
    /// Rechnet die Vorschau neu, wenn sich etwas geändert hat.
    fn render_look(&mut self, r: &mut RenderAsk, ctx: &Context) {
        let key = r.key();
        // Beim Ziehen kommt erst das begonnene Bild zu Ende, sonst wäre keines zu sehen.
        if r.seen.as_ref() == Some(&key) || r.loading || r.fetching || (key.rough && r.rough) {
            return;
        }
        let rough = key.rough;
        let (rect, base) = (self.ui.canvas, self.render_cam(r));
        let (Some(d), Some(base)) = (self.mm(), base) else { return };
        d.shot = Some(r.shot.clone());
        (r.seen, r.rough) = (Some(key), rough);
        let film = r.rolling().then(|| (d.twin(), r.film.clone(), f64::from(r.at)));
        let size = if r.page == Page::Film { r.film.size } else { [r.shot.w, r.shot.h] };
        let (cam, parts) = (d.shot_cam(base, size, rect), if film.is_some() { vec![] } else { d.render_parts() });
        let n = r.turn.fetch_add(1, Ordering::Relaxed) + 1;
        let beam = self.cad.beam.clone();
        // Auf der Grafikkarte reicht es auch für die volle Schärfe des Schirms.
        let fine = if beam.as_ref().is_some_and(|b| b.alive()) { f64::from(ctx.pixels_per_point().clamp(1.0, 2.0)) } else { 1.0 };
        let k = (400.0 / size[0] as f64).min(300.0 / size[1] as f64) * if rough { 0.5 } else { fine };
        let steps: &[usize] = if rough { &[4] } else { &[6, 18, 48, 120] };
        let rays = steps[steps.len() - 1];
        let shot = Shot { rays, ..r.shot.clone() };
        let (turn, tx, ctx) = (r.turn.clone(), r.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let (parts, cam, mut shot) = match film {
                Some((mut d, a, at)) => {
                    let reel = Reel::new(&mut d, &a, cam, &shot, rect);
                    let time = at * a.length(&d);
                    a.pose(&mut d, None, time);
                    let (c, s) = reel.at(&a, at);
                    (d.render_parts(), c, Shot { rays, ..s })
                }
                None => (parts, cam, shot),
            };
            (shot.w, shot.h) = (((size[0] as f64 * k) as usize).max(1), ((size[1] as f64 * k) as usize).max(1));
            let mut s = Studio::new(beam.as_deref(), &parts, &cam, &shot);
            let mut film = Film::new(shot.w, shot.h, false);
            // Vor einer Kulisse rechnet das Bild immer mit Perspektive.
            let cam = Camera { persp: cam.persp || shot.scene.place.is_some() && !shot.transparent, ..cam };
            for (i, rays) in steps.iter().enumerate() {
                let (start, more) = (Instant::now(), rays - film.rays);
                if !s.expose(&mut film, more, &|_| turn.load(Ordering::Relaxed) == n) {
                    return;
                }
                let speed = (!rough && i > 0).then(|| (shot.w * shot.h * more) as f64 / start.elapsed().as_secs_f64().max(1e-3));
                let _ = tx.send(Small { turn: n, w: shot.w, h: shot.h, px: s.job.develop(&film), cam, lens: shot.lens, speed, last: i + 1 == steps.len() });
                ctx.request_repaint();
            }
        });
    }
    /// Vorschau; Ziehen ändert den Blick, ein Klick stellt scharf oder richtet die gewählte Leuchte aus.
    fn render_stage(&mut self, ui: &mut Ui, r: &mut RenderAsk, views: &[Saved]) {
        let k = tk();
        let (b, x) = ui.allocate_exact_size(vec2(400.0, 300.0), Sense::click_and_drag());
        ui.painter().rect_filled(b, k.rad(0.6), k.panel3);
        let s = if r.page == Page::Film { r.film.size } else { [r.shot.w, r.shot.h] }.map(|v| v as f32);
        let q = Rect::from_center_size(b.center(), Vec2::from(s) * (b.width() / s[0]).min(b.height() / s[1]));
        match &r.tex {
            Some(x) => {
                if r.shot.transparent {
                    crate::widgets::checker(ui.painter(), q, 8.0);
                }
                ui.painter().image(x.id(), q, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            }
            None => _ = ui.painter().text(b.center(), Align2::CENTER_CENTER, t("Vorschau wird berechnet …", "Calculating preview…"), FontId::proportional(12.5), k.muted),
        }
        self.stage_move(ui, r, &x, q, views);
        let lamp = r.shot.lamps.get(r.lamp).filter(|_| r.page == Page::Light);
        let mark = match r.page {
            Page::Camera if r.shot.lens.blur > 0.0 => Some(r.shot.lens.focus),
            Page::Light => lamp.map(|l| l.aim),
            _ => None,
        };
        let (Some(mark), Some((cam, lens))) = (mark, r.view) else {
            if r.page == Page::Film {
                ui.add_space(4.0);
                if slider(ui, t("Stelle im Film", "Position in the movie"), &mut r.at, 0.0..=1.0, "").changed() {
                    r.still = false;
                }
            }
            return stage_help(ui, r);
        };
        let (w, h) = (q.width() as f64, q.height() as f64);
        if let Some(d) = self.m() {
            super::mark::preview(d, &cam, lens.far(), q, ui.painter());
        }
        if let Some((p, _)) = mark.and_then(|p| cam.project_from(p, w, h, lens.far())) {
            let c = q.min + vec2(p[0] as f32, p[1] as f32);
            if q.contains(c) {
                for (w, col) in [(3.0, Color32::from_black_alpha(130)), (1.5, k.accent2)] {
                    ui.painter().circle_stroke(c, 8.0, Stroke::new(w, col));
                    ui.painter().circle_filled(c, w, col);
                }
            }
        }
        let x = x.on_hover_cursor(CursorIcon::Crosshair);
        if let Some(p) = x.interact_pointer_pos().filter(|p| x.clicked() && q.contains(*p)) {
            let at = p - q.min;
            let (o, d) = cam.ray_from([f64::from(at.x), f64::from(at.y)], w, h, lens.far());
            let hit: Option<V3> = self.m().and_then(|m| {
                let list: Vec<_> = m.render_parts().into_iter().map(|p| p.item.solid).collect();
                Tree::new(&list).hit(o, d, 1e9).map(|h| mad(o, d, f64::from(h.t)))
            });
            match hit {
                Some(p) if r.page == Page::Camera => r.shot.lens.focus = Some(p),
                Some(p) => {
                    if let Some(l) = r.shot.lamps.get_mut(r.lamp) {
                        l.aim = Some(p);
                    }
                }
                None => self.toast(t("Dort ist kein Körper.", "There is no body there.")),
            }
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            hint(ui, if r.page == Page::Camera { t("Ins Bild klicken, wo es scharf sein soll.", "Click the image where it should be sharp.") } else { t("Ins Bild klicken, wohin die Leuchte zeigen soll.", "Click the image where the light should point.") });
            if mark.is_some() && ui.small_button(t("Auf die Mitte", "To the center")).clicked() {
                if r.page == Page::Camera {
                    r.shot.lens.focus = None;
                } else if let Some(l) = r.shot.lamps.get_mut(r.lamp) {
                    l.aim = None;
                }
            }
        });
        stage_help(ui, r);
    }
    fn page_picture(&mut self, ui: &mut Ui, r: &mut RenderAsk) {
        let s = &mut r.shot;
        for (n, v) in [(t("Breite", "Width"), &mut s.w), (t("Höhe", "Height"), &mut s.h)] {
            field(ui, n, |ui| _ = ui.add_sized(vec2(110.0, 24.0), DragValue::new(v).range(64..=8000).suffix(" px")));
        }
        field(ui, t("Qualität", "Quality"), |ui| _ = choice(ui, "render-rays", &mut s.rays, &qualities(), 130.0));
        percent(ui, t("Rauschen glätten", "Smooth noise"), &mut s.clean, 100.0);
        percent(ui, t("Helligkeit", "Brightness"), &mut s.bright, 300.0);
        let set = s.scene.place.is_some() && !s.transparent;
        if !set {
            crate::widgets::tick(ui, &mut s.floor, t("Boden mit Schatten", "Floor with shadows"));
        }
        if s.floor && !set {
            percent(ui, t("Spiegelung im Boden", "Floor reflection"), &mut s.mirror, 100.0);
        }
        crate::widgets::tick(ui, &mut s.transparent, t("Hintergrund durchsichtig", "Transparent background"));
        if !s.transparent && s.scene.on() {
            hint(ui, t("Den Hintergrund wählst du unter „Umgebung“.", "Choose the background under “Environment”."));
        } else if !s.transparent {
            let mut own = s.back.is_some();
            ui.horizontal(|ui| {
                if crate::widgets::tick(ui, &mut own, t("Eigene Farbe", "Custom color")).changed() {
                    s.back = own.then_some([238, 240, 244]);
                }
                if let Some(c) = &mut s.back {
                    color3_button(ui, c, t("Hintergrundfarbe", "Background color"));
                }
            });
        }
        ui.add_space(4.0);
        crate::widgets::tick(ui, &mut r.layers, t("In Ebenen übergeben", "Hand over as layers")).on_hover_text(t("Hintergrund, Schatten, Spiegelung, Farbe, Glanz und Tiefe einzeln, dazu je Körper eine gespeicherte Auswahl", "Background, shadow, reflection, color, gloss and depth separately, plus a saved selection for each body"));
        let s = &r.shot;
        if self.cad.speed > 0.0 {
            ui.add_space(4.0);
            hint(ui, &format!("{} {}", t("Dauer:", "Duration:"), span((s.w * s.h * s.rays) as f64 / self.cad.speed)));
        }
        let set = s.scene.place.is_some() && !s.transparent;
        match self.cad.beam.as_ref().filter(|b| b.alive() && !set) {
            Some(b) => hint(ui, &format!("{} {}", t("Rechnet auf:", "Calculated on:"), b.name)),
            None => hint(ui, t("Rechnet auf dem Prozessor.", "Calculated on the processor.")),
        }
    }
    fn page_camera(&mut self, ui: &mut Ui, r: &mut RenderAsk, views: &[Saved]) {
        let mut list = vec![(None, t("Aktueller Blick", "Current view"))];
        list.extend(views.iter().enumerate().map(|(i, v)| (Some(i), v.name.as_str())));
        let was = r.cam;
        field(ui, t("Kamera", "Camera"), |ui| {
            choice(ui, "render-cam", &mut r.cam, &list, 130.0);
            if let Some(i) = r.cam && icon_button(ui, Icon::Trash, 22.0, false, t("Kamera löschen", "Delete camera")).clicked() {
                self.drop_cam(r, i);
            }
        });
        if let Some(l) = r.cam.filter(|_| r.cam != was).and_then(|i| views.get(i)).and_then(|v| v.lens) {
            r.shot.lens = l;
        }
        let persp = self.render_cam(r).is_none_or(|c| c.persp);
        let l = &mut r.shot.lens;
        if persp {
            let mut mm = l.mm as f32;
            if slider_log(ui, t("Brennweite", "Focal length"), &mut mm, 14.0..=300.0, "mm").changed() {
                l.mm = f64::from(mm);
            }
            ui.horizontal(|ui| {
                for v in [18.0, 28.0, NORMAL, 85.0, 200.0] {
                    if ui.selectable_label((l.mm - v).abs() < 0.5, RichText::new(format!("{v:.0}")).size(11.5)).clicked() {
                        l.mm = v;
                    }
                }
            });
            hint(ui, t("Der Ausschnitt bleibt, die Perspektive ändert sich: kleine Werte wirken weit und dramatisch, große flach und ruhig.", "The framing stays, the perspective changes: small values look wide and dramatic, large ones flat and calm."));
        } else {
            hint(ui, t("Die Ansicht ist ohne Perspektive, darum gibt es keine Brennweite.", "The view has no perspective, so there is no focal length."));
        }
        section(ui, t("Schärfentiefe", "Depth of Field"));
        let mut b = l.blur as f32;
        percent(ui, t("Unschärfe davor und dahinter", "Blur in front and behind"), &mut b, 100.0);
        l.blur = f64::from(b);
        if l.blur == 0.0 {
            hint(ui, t("Bei 0 % ist alles scharf.", "At 0% everything is sharp."));
        }
        ui.add_space(6.0);
        if crate::widgets::primary(ui, t("Als Kamera merken", "Save as Camera")).clicked() {
            if let Some(cam) = self.render_cam(r) {
                self.keep_cam(r, cam);
            }
        }
        hint(ui, t("Gemerkte Kameras stehen links im Browser unter „Ansichten“ und dienen der Kamerafahrt als Stationen.", "Saved cameras are listed under “Views” in the browser on the left and serve as stops for the camera flight."));
    }
    /// Hintergrund: wie bisher, eine Kulisse oder ein eigenes Foto.
    fn backdrop_ui(&mut self, ui: &mut Ui, r: &mut RenderAsk) {
        #[derive(Clone, Copy, PartialEq)]
        enum Back {
            Plain,
            Place(Place),
            Photo,
        }
        let mut list = vec![(Back::Plain, t("Farbe oder Umgebung", "Color or environment"))];
        list.extend(Place::ALL.iter().map(|p| (Back::Place(*p), loc(p.name(de())))));
        list.push((Back::Photo, t("Eigenes Foto …", "Custom photo…")));
        let s = &r.shot.scene;
        let mut b = if r.fetching || s.photo.is_some() { Back::Photo } else { s.place.map_or(Back::Plain, Back::Place) };
        let mut pick = false;
        field(ui, t("Hintergrund", "Background"), |ui| {
            if choice(ui, "render-back", &mut b, &list, 150.0) {
                pick = b == Back::Photo;
                if !pick {
                    let s = &mut r.shot.scene;
                    (s.photo, s.image) = (None, None);
                    s.place = if let Back::Place(p) = b { Some(p) } else { None };
                    r.shot.transparent &= s.place.is_none();
                }
            }
        });
        if r.fetching || r.shot.scene.photo.is_some() {
            ui.horizontal(|ui| {
                if r.fetching {
                    ui.spinner();
                }
                ui.add(Label::new(RichText::new(r.shot.scene.photo.as_ref().map_or_else(String::new, |p| crate::files::file_name(p))).size(12.0)).truncate());
            });
            pick |= ui.button(t("Anderes Foto …", "Another Photo…")).clicked();
            hint(ui, t("Das Foto füllt das Bild. Blickwinkel und Licht stellst du passend dazu ein, der Boden fängt den Schatten auf.", "The photo fills the image. Match the viewing angle and light to it; the floor catches the shadow."));
        }
        if pick && let Some(p) = self.picker().add_filter(t("Fotos", "Photos"), &PHOTOS).pick_file() {
            r.shot.transparent = false;
            r.load_photo(p, ui.ctx());
        }
        let s = &mut r.shot.scene;
        if s.place.is_some() {
            let mut p = s.scale * 100.0;
            if slider(ui, t("Maßstab der Kulisse", "Scale of the scenery"), &mut p, 20.0..=400.0, "%").changed() {
                s.scale = p / 100.0;
            }
            let mut a = (s.turn + 180.0).rem_euclid(360.0) - 180.0;
            if slider(ui, t("Kulisse drehen", "Rotate scenery"), &mut a, -180.0..=180.0, "°").changed() {
                s.turn = a;
            }
            percent(ui, t("Unschärfe der Ferne", "Blur in the distance"), &mut s.haze, 100.0);
            if r.shot.transparent {
                hint(ui, t("Unter „Bild“ ist der Hintergrund auf durchsichtig gestellt, darum ist die Kulisse nicht zu sehen.", "The background is set to transparent under “Image”, so the scenery is not visible."));
            }
        }
    }
    fn page_around(&mut self, ui: &mut Ui, r: &mut RenderAsk) {
        self.backdrop_ui(ui, r);
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(4.0);
        let mut list: Vec<(Option<Env>, &str)> = Env::ALL.iter().map(|e| (Some(*e), loc(e.name(de())))).collect();
        list.push((None, t("Eigenes Bild …", "Custom image…")));
        let own = r.shot.pano.is_some() || r.loading;
        let mut e = (!own).then_some(r.shot.env);
        let mut pick = false;
        field(ui, t("Umgebung", "Environment"), |ui| pick = choice(ui, "render-env", &mut e, &list, 130.0) && e.is_none());
        if let Some(e) = e {
            if own {
                r.plain();
            }
            r.shot.env = e;
        }
        if own {
            ui.horizontal(|ui| {
                let name = r.shot.pano.as_ref().map_or_else(String::new, |p| crate::files::file_name(p));
                if r.loading {
                    ui.spinner();
                }
                ui.add(Label::new(RichText::new(name).size(12.0)).truncate());
            });
            pick |= ui.button(t("Anderes Bild …", "Another Image…")).clicked();
        }
        if pick && let Some(p) = self.picker().add_filter(t("Rundumbilder", "Panoramas"), &SKIES).pick_file() {
            r.load(p, ui.ctx());
        }
        let s = &mut r.shot;
        percent(ui, t("Licht der Umgebung", "Light from the environment"), &mut s.glow, 300.0);
        let mut a = ((s.turn + 180.0).rem_euclid(360.0) - 180.0) as f32;
        if slider(ui, t("Drehung", "Rotation"), &mut a, -180.0..=180.0, "°").changed() {
            s.turn = f64::from(a);
        }
        if own && !s.scene.on() {
            let mut see = s.back.is_none();
            if crate::widgets::tick(ui, &mut see, t("Hinter dem Modell zeigen", "Show behind the model")).changed() {
                s.back = (!see).then_some([238, 240, 244]);
            }
        }
        hint(ui, t("Ein eigenes Bild muss einmal ringsum reichen, doppelt so breit wie hoch. HDR und EXR bringen echtes Licht mit, JPG und PNG gehen auch.", "A custom image must cover the full surroundings, twice as wide as high. HDR and EXR bring real light, JPG and PNG work too."));
    }
    fn page_film(&mut self, ui: &mut Ui, r: &mut RenderAsk, views: &[Saved]) {
        let study = self.m().is_some_and(|d| !d.design.model.asm.study.keys.is_empty());
        let a = &mut r.film;
        let mut list = vec![(Ride::Turn, t("Objekt dreht sich", "Object Turns")), (Ride::Orbit, t("Kamera kreist", "Camera Circles")), (Ride::Flight, t("Kamerafahrt", "Camera Flight"))];
        if study {
            list.push((Ride::Study, t("Bewegungsstudie", "Motion Study")));
        }
        field(ui, t("Bewegung", "Motion"), |ui| _ = choice(ui, "film-way", &mut a.way, &list, 130.0));
        if a.way != Ride::Study {
            field(ui, t("Dauer", "Duration"), |ui| _ = ui.add_sized(vec2(110.0, 24.0), DragValue::new(&mut a.secs).range(0.5..=120.0).speed(0.05).max_decimals(1).suffix(" s")));
            if study {
                crate::widgets::tick(ui, &mut a.moves, t("Bewegungsstudie dabei abspielen", "Play the motion study as well"));
            }
        }
        match a.way {
            Ride::Turn => {
                crate::widgets::tick(ui, &mut a.left, t("Andersherum drehen", "Turn the other way"));
                hint(ui, t("Das Objekt dreht sich wie auf einem Drehteller. Kamera, Hintergrund und Licht stehen still.", "The object turns as if on a turntable. Camera, background and light stand still."));
            }
            Ride::Orbit => {
                crate::widgets::tick(ui, &mut a.left, t("Andersherum kreisen", "Circle the other way"));
                let photo = a.lit && r.shot.scene.photo.is_some();
                hint(ui, if photo { t("Ein eigenes Foto hat nur eine Blickrichtung und bleibt hinter dem Objekt stehen. Für eine Runde passt ein Untergrund wie Tisch oder Beton.", "Your own photo has only one viewing direction and stays behind the object. For a full circle, choose a ground such as table or concrete.") } else { t("Das Objekt steht fest, die Kamera fährt einmal darum herum. Der Hintergrund zieht dabei vorbei.", "The object stays in place while the camera travels around it once. The background moves past.") });
            }
            Ride::Flight => {}
            Ride::Study => {}
        }
        if a.way == Ride::Flight {
            self.stops_ui(ui, r, views);
        }
        let a = &mut r.film;
        section(ui, t("Ausgabe", "Output"));
        self.film_format_ui(ui, a);
        let n = self.m().map_or(1.0, |d| (a.length(d) * a.fps as f64).round().max(1.0));
        let mut text = format!("{n} {}", t("Einzelbilder", "frames"));
        if a.lit && self.cad.speed > 0.0 {
            text += &format!(" · {}", span(n * (a.size[0] * a.size[1] * a.rays) as f64 / self.cad.speed));
        }
        hint(ui, &text);
    }
    /// Stationen der Kamerafahrt, gleich hier anzulegen und zu ändern.
    fn stops_ui(&mut self, ui: &mut Ui, r: &mut RenderAsk, views: &[Saved]) {
        section(ui, t("Stationen", "Stops"));
        let mut drop = None;
        for (i, v) in views.iter().enumerate() {
            ui.horizontal(|ui| {
                let mut on = !r.film.skip.contains(&i);
                if crate::widgets::tick(ui, &mut on, "").on_hover_text(t("Bei der Fahrt anfahren", "Include in the flight")).changed() {
                    r.film.skip.retain(|x| *x != i);
                    if !on {
                        r.film.skip.push(i);
                    }
                }
                if ui.selectable_label(r.still && r.cam == Some(i), &v.name).on_hover_text(t("In der Vorschau zeigen", "Show in the preview")).clicked() {
                    r.go(i, v);
                }
                if icon_button(ui, Icon::Trash, 20.0, false, t("Kamera löschen", "Delete camera")).clicked() {
                    drop = Some(i);
                }
            });
        }
        if let Some(i) = drop {
            return self.drop_cam(r, i);
        }
        let few = r.stops(views).len() < 2;
        if few {
            hint(ui, t("Eine Fahrt braucht mindestens zwei Stationen. Blick in der Vorschau einstellen und hinzufügen, oder eine Fahrt vorschlagen lassen.", "A flight needs at least two stops. Set the view in the preview and add it, or let PixelFlop suggest a flight."));
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("+ Station aus diesem Blick", "+ Stop from This View")).clicked() {
                // Zeigt die Vorschau gerade die Fahrt, zählt ihr Blick an dieser Stelle.
                let list: Vec<_> = r.stops(views).iter().map(|v| (v.cam, v.lens.unwrap_or(r.shot.lens))).collect();
                let way = r.rolling().then(|| ride::flight(&list, r.film.round, f64::from(r.at))).flatten().map(|(c, _)| c);
                if let Some(cam) = way.or_else(|| self.render_cam(r)) {
                    if views.iter().any(|v| v.cam == cam) {
                        self.toast(t("Diesen Blick gibt es schon als Station. Ändere ihn erst in der Vorschau.", "This view is already a stop. Change it in the preview first."));
                    } else {
                        self.keep_cam(r, cam);
                        r.still = true;
                    }
                }
            }
            if let Some((i, v)) = r.from.filter(|_| r.still && r.cam.is_none()).and_then(|i| Some((i, views.get(i)?))) && ui.button(t("{} anpassen", "Update {}").replace("{}", &v.name)).on_hover_text(t("Übernimmt den gezeigten Blick für diese Station", "Uses the view shown for this stop")).clicked() {
                let (lens, look) = (r.shot.lens, r.look);
                if let (Some(d), Some(cam)) = (self.mm(), look) {
                    d.design.edit(t("Kamera ändern", "Change Camera"), |m| if let Some(v) = m.views.get_mut(i) { (v.cam, v.lens) = (cam, Some(lens)) });
                    d.touch();
                    (r.cam, r.from, r.seen) = (Some(i), None, None);
                }
            }
            if few && ui.button(t("Fahrt vorschlagen", "Suggest a Flight")).clicked() {
                let (lens, cam) = (r.shot.lens, self.render_cam(r));
                if let (Some(d), Some(cam)) = (self.mm(), cam) {
                    let b = d.extent();
                    let base = d.view_now(String::new());
                    let list = ride::tour(&cam, if b.is_empty() { cam.target } else { b.center() });
                    d.design.edit(t("Fahrt vorschlagen", "Suggest a Flight"), |m| {
                        for cam in list {
                            let name = cam_name(&m.views);
                            m.views.push(Saved { name, cam, lens: Some(lens), ..base.clone() });
                        }
                    });
                    d.touch();
                    (r.cam, r.from, r.still, r.at, r.seen) = (None, None, false, 0.0, None);
                }
            }
        });
        if !few {
            crate::widgets::tick(ui, &mut r.film.round, t("Am Ende zurück zum Anfang", "Return to the start at the end"));
            if r.still && ui.button(t("Fahrt ansehen", "View Flight")).clicked() {
                r.still = false;
            }
        }
    }
    pub fn render_done(&mut self, r: RenderAsk) {
        let shot = r.shot.clone();
        self.cad.shot = shot.clone();
        let (rect, base) = (self.ui.canvas, self.render_cam(&r));
        let (Some(d), Some(base)) = (self.mm(), base) else { return };
        d.keep_shot(&shot);
        if r.page == Page::Film {
            let cam = d.shot_cam(base, r.film.size, rect);
            return self.film_start(r.film, Some(cam), rect);
        }
        let (parts, cam, title) = (d.render_parts(), d.shot_cam(base, [shot.w, shot.h], rect), cad_stem(&d.title));
        let work = self.work(t("Rendere", "Rendering"));
        let label = self.m().and_then(|d| d.note_layer(&cam, shot.w as u32, shot.h as u32, Some(shot.lens.far())));
        let (beam, names) = (self.cad.beam.clone(), r.layers.then(|| self.m().map(CadDoc::part_names).unwrap_or_default()));
        self.spawn(t("Rendere", "Rendering"), move || {
            let doc = picture(beam.as_deref(), &parts, &cam, &shot, &title, names.as_deref(), &|p| work.go(p));
            Box::new(move |a: &mut App| {
                a.work_end(&work);
                let Some(mut doc) = doc else { return };
                doc.layers.extend(label);
                a.set_space(false);
                a.add_doc(doc, title, None, t("Gerendert", "Rendered"));
            })
        });
    }
    /// Fragt nach dem Ziel und schreibt den Film im Hintergrund.
    pub fn film_start(&mut self, a: FilmAsk, cam: Option<Camera>, rect: Option<Rect>) {
        let last = self.cad.shot.clone();
        let Some(d) = self.m() else { return };
        let (name, mut twin, shot) = (cad_stem(&d.title), d.twin(), d.last_shot(&last));
        twin.cam = cam.unwrap_or(twin.cam);
        let ext = a.video.map_or(a.format.ext(), |v| v.ext());
        let p = if a.single {
            self.picker().pick_folder()
        } else {
            self.picker().add_filter(ext.to_uppercase(), &[ext]).set_file_name(format!("{name}.{ext}")).save_file().map(|p| crate::files::with_ext(p, ext))
        };
        let Some(p) = p else { return };
        let beam = self.cad.beam.clone();
        let work = self.work(t("Film wird berechnet", "Calculating movie"));
        self.spawn(t("Exportiere", "Exporting"), move || {
            let r = film_make(beam.as_deref(), twin, &a, &shot, rect, &p, &name, &|x| work.go(x));
            Box::new(move |a: &mut App| {
                a.work_end(&work);
                match r {
                    Ok(true) => a.toast(format!("{} {}", t("Exportiert:", "Exported:"), crate::files::file_name(&p))),
                    Ok(false) => a.toast(t("Abgebrochen.", "Canceled.")),
                    Err(e) => a.error(msg(e.message(de()))),
                }
            })
        });
    }
    fn work(&mut self, name: &str) -> Work {
        let w = Work::new(name);
        self.cad.work.push(w.clone());
        w
    }
    fn work_end(&mut self, w: &Work) {
        self.cad.work.retain(|x| !x.stop.same(&w.stop));
    }
    /// Stand der laufenden Berechnung in der Fußleiste; `false`, wenn es keine gibt.
    pub fn work_ui(&self, ui: &mut Ui) -> bool {
        let Some(w) = self.cad.work.first() else { return false };
        let k = tk();
        let p = w.part.load(Ordering::Relaxed) as f32 / 1000.0;
        ui.label(RichText::new(format!("{} … {:.0} %", w.name, p * 100.0)).size(11.5).color(k.muted));
        let (r, _) = ui.allocate_exact_size(vec2(110.0, 5.0), Sense::hover());
        ui.painter().rect_filled(r, 2.5, k.panel3);
        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(r.width() * p.clamp(0.0, 1.0), r.height())), 2.5, k.accent);
        if ui.add(Button::new(RichText::new(t("Abbrechen", "Cancel")).size(11.5).color(k.accent2)).frame(false)).clicked() {
            w.stop.set();
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        true
    }
}
pub fn qualities() -> [(usize, &'static str); 4] {
    [(24, t("Schnell", "Fast")), (96, t("Gut", "Good")), (300, t("Sehr gut", "Very good")), (900, t("Beste", "Best"))]
}
fn percent(ui: &mut Ui, name: &str, v: &mut f32, max: f32) {
    let mut p = *v * 100.0;
    if slider(ui, name, &mut p, 0.0..=max, "%").changed() {
        *v = p / 100.0;
    }
}
fn degrees(ui: &mut Ui, name: &str, v: &mut f64, lo: f32, hi: f32) {
    let mut p = *v as f32;
    if slider(ui, name, &mut p, lo..=hi, "°").changed() {
        *v = f64::from(p);
    }
}
fn page_light(ui: &mut Ui, r: &mut RenderAsk) {
    let s = &mut r.shot;
    section(ui, t("Eigene Leuchten", "Custom Lights"));
    ui.horizontal_wrapped(|ui| {
        for (i, l) in s.lamps.iter().enumerate() {
            let text = RichText::new(format!("{} {}", i + 1, loc(l.form.name(de()))));
            if ui.selectable_label(r.lamp == i, if l.on { text } else { text.weak().strikethrough() }).clicked() {
                r.lamp = i;
            }
        }
        ui.menu_button(t("+ Leuchte", "+ Light"), |ui| {
            for f in Form::ALL {
                if ui.button(loc(f.name(de()))).clicked() {
                    // Jede neue Leuchte kommt von einer anderen Seite.
                    let n = s.lamps.len();
                    s.lamps.push(Lamp { way: [[-120.0, 45.0], [-20.0, 25.0], [90.0, 55.0]][n % 3], ..Lamp::new(f) });
                    r.lamp = n;
                    ui.close();
                }
            }
        });
    });
    let mut drop = false;
    if let Some(l) = s.lamps.get_mut(r.lamp) {
        ui.horizontal(|ui| {
            crate::widgets::tick(ui, &mut l.on, t("Eingeschaltet", "Switched on"));
            color3_button(ui, &mut l.color, t("Lichtfarbe", "Light color"));
            drop = icon_button(ui, Icon::Trash, 22.0, false, t("Leuchte löschen", "Delete light")).clicked();
        });
        percent(ui, t("Stärke", "Strength"), &mut l.power, 500.0);
        degrees(ui, t("Richtung", "Direction"), &mut l.way[0], -180.0, 180.0);
        degrees(ui, t("Höhe", "Height"), &mut l.way[1], -30.0, 90.0);
        if l.form == Form::Spot {
            degrees(ui, t("Lichtkegel", "Beam angle"), &mut l.angle, 5.0, 120.0);
        }
        for (n, v, lo, hi) in [(t("Abstand", "Distance"), &mut l.far, 60.0, 500.0), (t("Größe", "Size"), &mut l.size, 1.0, 200.0)] {
            let mut p = (*v * 100.0) as f32;
            if slider(ui, n, &mut p, lo..=hi, "%").on_hover_text(t("Im Verhältnis zur Größe des Modells", "Relative to the size of the model")).changed() {
                *v = f64::from(p) / 100.0;
            }
        }
        hint(ui, t("Je größer die Leuchte, desto weicher die Schatten.", "The larger the light, the softer the shadows."));
    } else {
        hint(ui, t("Fläche für weiches Licht, Punkt für Licht nach allen Seiten, Strahler für einen Kegel.", "Area for soft light, point for light in all directions, spotlight for a cone."));
    }
    if drop {
        s.lamps.remove(r.lamp);
        r.lamp = r.lamp.saturating_sub(1);
    }
    section(ui, t("Sonne", "Sun"));
    percent(ui, t("Sonnenlicht", "Sunlight"), &mut s.power, 300.0);
    degrees(ui, t("Sonne: Richtung", "Sun: direction"), &mut s.sun[0], -180.0, 180.0);
    degrees(ui, t("Sonne: Höhe", "Sun: height"), &mut s.sun[1], 2.0, 90.0);
    percent(ui, t("Weiche Schatten", "Soft shadows"), &mut s.soft, 100.0);
}
