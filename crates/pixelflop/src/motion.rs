//! Bewegung in der Zeitleiste: Schlüsselbilder, Videoclips, Tonspuren, Zwiebelhaut, Abspielen und der Export als Video.

use crate::app::App;
use crate::dialogs::{Dialog, End, field, footer};
use crate::film::{self, Film, Kind, Writer};
use crate::files::{file_name, stem, with_ext};
use crate::icons::Icon;
use crate::lang::t;
use crate::more::{Ask, Extra};
use crate::theme::{semibold, tk};
use crate::timeline::small;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::anim::{self, Options};
use pixelflop_core::audio;
use pixelflop_core::compose::Compositor;
use pixelflop_core::document::{Document, Layer, LayerId, LayerKind, SmartObject};
use pixelflop_core::io::flat::Format;
use pixelflop_core::io::write_atomic;
use pixelflop_core::motion::{Channel, Clip, Ease, Motion, Sound, channels};
use pixelflop_core::transform::{Resample, resample};
use pixelflop_sys::sound;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, channel, sync_channel};

/// Arbeitsspeicher für die Vorschau beim Abspielen.
const BUDGET: usize = 700 << 20;
const HEAD: f32 = 210.0;
const ROW: f32 = 24.0;

/// Gerechnete Bilder zu einem Stand des Dokuments.
struct Reel {
    key: (u64, u64),
    frames: Vec<Option<Arc<ColorImage>>>,
    done: usize,
    since: f64,
    rx: Receiver<Step>,
    stop: Arc<AtomicBool>,
    tone: Option<Arc<Vec<i16>>>,
    ready: bool,
}
enum Step {
    Tone(Option<Vec<i16>>),
    Frame(u32, ColorImage),
}
impl Drop for Reel {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}
struct Play {
    uid: u64,
    /// Beginn in Programmzeit; fehlt, solange gerechnet wird
    start: Option<f64>,
    from: u32,
    shown: Option<u32>,
    _voice: Option<sound::Playing>,
}
struct Export {
    done: Arc<AtomicU32>,
    total: u32,
    stop: Arc<AtomicBool>,
    rx: Receiver<Result<PathBuf, String>>,
}
pub struct Onion {
    pub on: bool,
    pub before: u32,
    pub after: u32,
    pub strength: f32,
}
type Key = (LayerId, Channel, u32);
enum Grip {
    Key(Key, u32),
    /// Clip oder Ton: ganz, linker Rand, rechter Rand; dazu der Stand beim Anfassen
    Clip(i8, Box<Clip>),
    Sound(i8, Box<Sound>),
}
pub struct Stage {
    /// Punkte je Einzelbild; 0 passt alles ein
    zoom: f32,
    left: f32,
    open: HashSet<LayerId>,
    pub sel: Option<Key>,
    pub tone: Option<usize>,
    pub onion: Onion,
    grip: Option<Grip>,
    reel: Option<Reel>,
    play: Option<Play>,
    tex: Option<TextureHandle>,
    skin: Option<((u64, u64), TextureHandle)>,
    peel: Option<((u64, u64), Receiver<ColorImage>)>,
    peaks: HashMap<PathBuf, Option<Arc<Vec<u8>>>>,
    waves: Option<(PathBuf, Receiver<Option<Vec<u8>>>)>,
    export: Option<Export>,
}
impl Default for Stage {
    fn default() -> Self {
        Self {
            zoom: 0.0,
            left: 0.0,
            open: HashSet::new(),
            sel: None,
            tone: None,
            onion: Onion { on: false, before: 2, after: 2, strength: 45.0 },
            grip: None,
            reel: None,
            play: None,
            tex: None,
            skin: None,
            peel: None,
            peaks: HashMap::new(),
            waves: None,
            export: None,
        }
    }
}
impl Stage {
    pub fn playing(&self) -> bool {
        self.play.is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Film(Kind),
    Loop(Format),
    /// Einzelne PNG-Dateien
    Stills,
}
impl What {
    fn name(self) -> &'static str {
        match self {
            What::Film(Kind::H264) => t("MP4 mit H.264, läuft überall", "MP4 with H.264, plays everywhere"),
            What::Film(Kind::Hevc) => t("MP4 mit HEVC, kleinere Dateien", "MP4 with HEVC, smaller files"),
            What::Film(Kind::ProRes) => t("ProRes 4444, zum Schneiden", "ProRes 4444, for editing"),
            What::Film(Kind::Avi) => t("AVI mit JPEG-Bildern, lizenzfrei", "AVI with JPEG frames, license-free"),
            What::Loop(Format::Gif) => t("GIF, ohne Ton", "GIF, without sound"),
            What::Loop(Format::WebP) => t("Bewegtes WebP, ohne Ton", "Animated WebP, without sound"),
            What::Loop(_) => t("Bewegtes PNG, ohne Ton", "Animated PNG, without sound"),
            What::Stills => t("Einzelne PNG-Dateien", "Single PNG files"),
        }
    }
    fn ext(self) -> &'static str {
        match self {
            What::Film(k) => k.ext(),
            What::Loop(f) => f.ext(),
            What::Stills => "png",
        }
    }
}
#[derive(Clone, Debug)]
pub struct FilmAsk {
    pub what: What,
    pub scale: f32,
    pub quality: f32,
    pub sound: bool,
    /// Erstes und letztes Einzelbild, ab 1 gezählt
    pub range: [u32; 2],
}

/// Zeit als Minuten, Sekunden und Bilder.
pub fn clock(f: u32, fps: f32) -> String {
    let s = f as f32 / fps.max(0.1);
    let whole = (s + 1e-4).floor();
    format!("{}:{:02}.{:02}", whole as u32 / 60, whole as u32 % 60, ((s - whole).max(0.0) * fps).round() as u32)
}
fn channel_name(c: Channel, l: &Layer) -> &'static str {
    match (c, &l.kind) {
        (Channel::Place, _) => t("Lage", "Position"),
        (Channel::Opacity, _) => t("Deckkraft", "Opacity"),
        (Channel::Style, _) => t("Stil", "Style"),
        (_, LayerKind::Text(_)) => "Text",
        (_, LayerKind::Shape(_)) => t("Form", "Shape"),
        (_, LayerKind::Smart(_)) => t("Smartfilter", "Smart Filters"),
        (_, LayerKind::Fill(_)) => t("Füllung", "Fill"),
        _ => t("Einstellung", "Setting"),
    }
}
fn ease_name(e: Ease) -> &'static str {
    match e {
        Ease::Linear => t("Gleichmäßig", "Linear"),
        Ease::Smooth => t("Weich", "Smooth"),
        Ease::In => t("Anfahren", "Ease In"),
        Ease::Out => t("Abbremsen", "Ease Out"),
        Ease::Back => t("Überschwingen", "Overshoot"),
        Ease::Bounce => t("Aufprallen", "Bounce"),
        Ease::Hold => t("Halten", "Hold"),
    }
}
fn clip_of(l: &Layer) -> Option<&Clip> {
    match &l.kind {
        LayerKind::Smart(SmartObject { clip, .. }) => clip.as_deref(),
        _ => None,
    }
}
fn clip_mut(d: &mut Document, id: LayerId) -> Option<&mut Clip> {
    match &mut d.layer_mut(id)?.kind {
        LayerKind::Smart(SmartObject { clip, .. }) => clip.as_deref_mut(),
        _ => None,
    }
}
/// Verschiebt Anfang, Ende oder den ganzen Clip um `n` Einzelbilder gegenüber `c`.
pub fn drag_clip(c: &Clip, side: i8, n: i64, fps: f32) -> Clip {
    let mut o = c.clone();
    let step = c.speed / fps;
    match side {
        0 => o.at = (i64::from(c.at) + n).clamp(-100_000, 1_000_000) as i32,
        -1 => {
            // Vor dem Anfang der Datei gibt es keine Bilder.
            let n = n.clamp(-((c.from / step + 0.001) as i64), i64::from(c.len) - 1);
            (o.at, o.len, o.from) = (c.at + n as i32, (i64::from(c.len) - n) as u32, (c.from + n as f32 * step).max(0.0));
        }
        _ => o.len = (i64::from(c.len) + n).clamp(1, i64::from(c.rest(fps))) as u32,
    }
    o
}
fn drag_sound(s: &Sound, side: i8, secs: f32, whole: f32) -> Sound {
    let mut o = s.clone();
    match side {
        0 => o.at = s.at + secs,
        -1 => {
            let d = secs.clamp(-s.from, s.len - 0.05);
            (o.at, o.from, o.len) = (s.at + d, s.from + d, s.len - d);
        }
        _ => o.len = (s.len + secs).clamp(0.05, (whole - s.from).max(0.05)),
    }
    o
}

/// Liefert alle Einzelbilder nacheinander mit fester Bildrate, egal ob Bildfolge oder Bewegung.
fn film_frames(doc: &Document, comp: &Compositor, range: std::ops::Range<u32>, to: &mut dyn FnMut(u32, pixelflop_core::buffer::PixelBuf) -> bool) {
    if doc.motion.is_some() {
        return doc.render_motion(comp, range, to);
    }
    let v = doc.render_frames(comp);
    let mut end = 0.0;
    let mut n = 0;
    for (p, ms) in v {
        end += f64::from(ms.max(10)) / 1000.0;
        while (f64::from(n) + 0.5) / f64::from(FOLGE) < end {
            if range.contains(&n) && !to(n, p.clone()) {
                return;
            }
            n += 1;
        }
    }
}
/// Bildrate, mit der eine Bildfolge zum Video wird.
const FOLGE: f32 = 30.0;
/// Bildrate und Zahl der Einzelbilder.
pub fn film_size(d: &Document) -> Option<(f32, u32)> {
    if let Some(m) = &d.motion {
        return Some((m.fps, m.length));
    }
    let t = d.timeline.as_ref().filter(|t| t.frames.len() > 1)?;
    let s: f32 = t.frames.iter().map(|f| f.ms.max(10) as f32 / 1000.0).sum();
    Some((FOLGE, ((s * FOLGE).round() as u32).max(1)))
}
/// Schreibt das Video. `tick` meldet den Fortschritt und bricht mit `false` ab.
pub fn write_film(doc: &Document, comp: &Compositor, a: &FilmAsk, p: &Path, tick: &mut dyn FnMut(u32) -> bool) -> Result<(), String> {
    let (fps, n) = film_size(doc).ok_or("0")?;
    let range = a.range[0].clamp(1, n) - 1..a.range[1].clamp(a.range[0].clamp(1, n), n);
    let count = range.end - range.start;
    let k = a.scale / 100.0;
    let mut size = [doc.width, doc.height].map(|v| ((v as f32 * k).round() as u32).max(2));
    if matches!(a.what, What::Film(_)) {
        // Videoformate brauchen gerade Kantenlängen.
        size = size.map(|v| (v & !1).max(2));
    }
    let tone = match a.what {
        What::Film(_) if a.sound => audio::mix(&doc.audio(), f64::from(range.start) / f64::from(fps), f64::from(count) / f64::from(fps)),
        _ => None,
    };
    let part = p.with_extension(format!("part.{}", a.what.ext()));
    let mut film = match a.what {
        What::Film(kind) => Some(Writer::create(&part, kind, size[0], size[1], f64::from(fps), a.quality / 100.0, tone.as_deref())?),
        _ => None,
    };
    let (mut fail, mut frames, mut done) = (None, vec![], 0);
    let alpha = matches!(a.what, What::Film(Kind::ProRes) | What::Loop(_) | What::Stills);
    film_frames(doc, comp, range, &mut |f, mut b| {
        if [b.w, b.h] != size {
            b = resample(&b, size[0], size[1], if k < 1.0 { Resample::Bilinear } else { Resample::Bicubic });
        }
        if !alpha {
            pixelflop_core::ops::on_matte(&mut b, [255; 4].into());
        }
        let r = match (&mut film, a.what) {
            (Some(w), _) => w.push(&b.data),
            (_, What::Stills) => {
                let q = p.with_file_name(format!("{}-{:05}.png", stem(&file_name(p)), f + 1));
                pixelflop_core::io::flat::encode(&b, &Default::default(), &pixelflop_core::io::flat::ExportOptions { format: Format::Png, ..Default::default() }).and_then(|b| write_atomic(&q, &b)).map_err(|e| e.message(crate::lang::de()))
            }
            _ => {
                frames.push((b, (1000.0 / fps).round() as u32));
                Ok(())
            }
        };
        done += 1;
        fail = r.err();
        if fail.is_none() && !tick(done) {
            fail = Some(String::new());
        }
        fail.is_none()
    });
    if fail.is_none() {
        fail = match (film, a.what) {
            (Some(w), _) => w.finish().and_then(|()| std::fs::rename(&part, p).map_err(|e| e.to_string())).err(),
            (_, What::Loop(f)) => {
                let loops = doc.motion.as_ref().map_or(0, |m| m.loops);
                anim::encode(&frames, f, &Options { loops, ..Default::default() }).and_then(|b| write_atomic(p, &b)).err().map(|e| e.message(crate::lang::de()))
            }
            _ => None,
        };
    } else {
        drop(film);
    }
    if fail.is_some() {
        let _ = std::fs::remove_file(&part);
    }
    fail.map_or(Ok(()), Err)
}
/// Öffnet ein Video als Dokument mit einer Videoebene.
pub fn film_document(p: &Path) -> Result<Document, String> {
    let mut f = Film::open(p)?;
    let first = f.at(0.0).ok_or("0")?;
    let mut d = Document::new(f.w, f.h, 72.0, None, "");
    let fps = ((f.fps * 1000.0).round() / 1000.0) as f32;
    d.motion = Some(Motion { fps, length: ((f.secs * f.fps).round() as u32).max(1), ..Default::default() });
    let c = make_clip(p, &f, fps, 0);
    d.layers = vec![d.clip_layer(&stem(&file_name(p)), first, c)];
    d.active = d.layers[0].id;
    Ok(d)
}
fn make_clip(p: &Path, f: &Film, fps: f32, at: i32) -> Clip {
    let mut c = Clip { path: p.into(), secs: f.secs as f32, fps: f.fps as f32, at, len: 1, from: 0.0, speed: 1.0, gain: 1.0, sound: audio::length(p).is_some(), off: false };
    c.len = c.rest(fps);
    c
}

impl App {
    pub fn motion_cmd(&mut self, x: Extra) {
        let title = x.name().trim_end_matches(['…', ' ']);
        match x {
            Extra::MotionNew => {
                self.tl.open = true;
                if self.d().is_some_and(|d| d.doc.motion.is_none()) {
                    self.edit(title, |d, _| {
                        d.start_motion(25.0, 5.0);
                        true
                    });
                }
            }
            Extra::MotionEnd => {
                self.mo.play = None;
                self.edit(title, |d, _| d.motion.take().is_some());
            }
            Extra::AddVideo => {
                if let Some(p) = self.picker().add_filter("Video", film::EXT).pick_file() {
                    self.add_video(p);
                }
            }
            Extra::AddSound => {
                if let Some(p) = self.picker().add_filter(t("Ton", "Sound"), audio::OPEN_EXT).pick_file() {
                    self.add_sound(p);
                }
            }
            Extra::CutClip => self.cut_here(),
            Extra::Onion => {
                self.mo.onion.on = !self.mo.onion.on;
                self.tl.open = true;
            }
            Extra::KeyHere => {
                let Some(id) = self.d().map(|d| d.doc.active) else { return };
                self.motion_cmd(Extra::MotionNew);
                self.mo.open.insert(id);
                self.edit(title, |d, _| {
                    // Alle vorhandenen Spuren der Ebene, sonst Lage und Deckkraft
                    let Some(l) = d.layer(id) else { return false };
                    let can = channels(l);
                    let have: Vec<Channel> = can.iter().copied().filter(|c| d.motion.as_ref().is_some_and(|m| m.track(id, *c).is_some())).collect();
                    let list = if have.is_empty() { can.into_iter().take(2).collect() } else { have };
                    list.into_iter().filter(|c| d.set_key(id, *c)).count() > 0
                });
            }
            Extra::ExportFilm => {
                let Some((_, n)) = self.d().and_then(|d| film_size(&d.doc)) else {
                    self.toast(t("Lege zuerst in der Zeitleiste eine Bewegung oder eine Bildfolge an.", "First create a motion or a frame animation in the timeline."));
                    return;
                };
                let kind = Kind::ALL.into_iter().find(|k| k.works()).unwrap_or(Kind::Avi);
                self.dialog = Some(Dialog::Ask(Ask::Film(FilmAsk { what: What::Film(kind), scale: 100.0, quality: 70.0, sound: true, range: [1, n] })));
            }
            _ => {}
        }
    }
    pub fn open_film(&mut self, p: PathBuf) {
        self.spawn(&format!("{} {}", t("Öffne", "Opening"), file_name(&p)), move || {
            let r = film_document(&p);
            Box::new(move |a: &mut App| match r {
                Ok(d) => {
                    a.add_doc(d, stem(&file_name(&p)), None, t("Video öffnen", "Open Video"));
                    a.tl.open = true;
                    a.set.add_recent(&p);
                    a.set.save();
                }
                Err(e) => a.film_failed(&e),
            })
        });
    }
    fn film_failed(&mut self, e: &str) {
        let more = if cfg!(any(target_os = "macos", target_os = "windows")) { "" } else { t(" Installiere dafür das Paket ffmpeg.", " Install the package ffmpeg for this.") };
        self.error(format!("{}{more} ({e})", t("Dieses Video lässt sich nicht verarbeiten.", "This video cannot be processed.")));
    }
    pub fn add_video(&mut self, p: PathBuf) {
        self.finish_modes();
        self.spawn(&format!("{} {}", t("Öffne", "Opening"), file_name(&p)), move || {
            let r = Film::open(&p).and_then(|mut f| Ok((f.at(0.0).ok_or("0")?, f)));
            Box::new(move |a: &mut App| match r {
                Ok((first, f)) => {
                    a.tl.open = true;
                    a.edit(t("Video einfügen", "Add Video"), |d, _| {
                        let fresh = d.motion.is_none();
                        d.start_motion(25.0, 5.0);
                        let Some((fps, cur)) = d.motion.as_ref().map(|m| (m.fps, m.cur)) else { return false };
                        let c = make_clip(&p, &f, fps, cur as i32);
                        let end = c.at as u32 + c.len;
                        if let Some(m) = d.motion.as_mut().filter(|m| fresh || m.length < end) {
                            m.length = end;
                        }
                        let first = if !d.color.translates() && d.color.profile.is_none() && d.depth == 8 { first } else { Arc::new(d.take(&first, &pixelflop_core::color::srgb())) };
                        let l = d.clip_layer(&stem(&file_name(&p)), first, c);
                        d.insert_above_active(l);
                        true
                    });
                }
                Err(e) => a.film_failed(&e),
            })
        });
    }
    pub fn add_sound(&mut self, p: PathBuf) {
        self.finish_modes();
        self.spawn(&format!("{} {}", t("Öffne", "Opening"), file_name(&p)), move || {
            let n = audio::length(&p);
            Box::new(move |a: &mut App| {
                let Some(len) = n else {
                    a.error(t("In dieser Datei steckt kein lesbarer Ton.", "This file contains no readable sound."));
                    return;
                };
                a.tl.open = true;
                a.edit(t("Ton einfügen", "Add Sound"), |d, _| {
                    d.start_motion(25.0, len);
                    let Some(m) = &mut d.motion else { return false };
                    m.sounds.push(Sound { name: stem(&file_name(&p)), path: p, at: m.cur as f32 / m.fps, from: 0.0, len, gain: 1.0, fade: [0.0; 2], mute: false });
                    true
                });
            })
        });
    }
    /// Teilt den gewählten Ton oder Clip an der Marke.
    fn cut_here(&mut self) {
        let tone = self.mo.tone;
        let ok = self.edit(t("Teilen", "Split"), |d, _| {
            if let (Some(i), Some(m)) = (tone, &mut d.motion) {
                let now = m.cur as f32 / m.fps;
                let Some(s) = m.sounds.get_mut(i) else { return false };
                let n = now - s.at;
                if n <= 0.01 || n >= s.len - 0.01 {
                    return false;
                }
                let mut b = s.clone();
                (b.at, b.from, b.len, b.fade[0]) = (now, s.from + n, s.len - n, 0.0);
                (s.len, s.fade[1]) = (n, 0.0);
                m.sounds.insert(i + 1, b);
                return true;
            }
            d.cut_clip(d.active).is_some()
        });
        if !ok {
            self.toast(t("Stelle die Marke in einen Videoclip oder Ton und wähle ihn aus.", "Place the playhead inside a video clip or sound and select it."));
        }
    }
    /// Springt in der Bewegung zu einem Einzelbild.
    pub fn go_time(&mut self, f: u32) {
        if self.d().and_then(|d| d.doc.motion.as_ref()).is_none_or(|m| m.cur == f.min(m.length - 1)) {
            return;
        }
        self.finish_modes();
        if let Some(d) = self.dm() {
            d.doc.show_time(f);
            d.commit_merged(t("Zeit wählen", "Go to Time"));
            d.touch_all();
        }
    }
    pub fn play_motion(&mut self) {
        if self.mo.play.take().is_some() {
            return;
        }
        let Some((uid, cur, n)) = self.d().and_then(|d| d.doc.motion.as_ref().map(|m| (d.uid, m.cur, m.length))) else { return };
        self.finish_modes();
        self.tl.open = true;
        self.mo.play = Some(Play { uid, start: None, from: if cur + 1 >= n { 0 } else { cur }, shown: None, _voice: None });
        self.reel_start();
    }
    /// Rechnet die Vorschau, sofern sie für diesen Stand fehlt.
    fn reel_start(&mut self) {
        let Some(d) = self.d() else { return };
        // Der Ort der Marke ändert den Stand, nicht aber das Video.
        let key = (d.uid, d.hist.current().id);
        if self.mo.reel.as_ref().is_some_and(|r| r.key == key) {
            return;
        }
        let Some(m) = &d.doc.motion else { return };
        let (doc, comp, ctx) = (d.doc.clone(), d.comp.clone(), self.ctx.clone());
        let (n, from) = (m.length, self.mo.play.as_ref().map_or(0, |p| p.from));
        let k = (BUDGET as f32 / 4.0 / n as f32 / (doc.width as f32 * doc.height as f32)).sqrt().min(1.0);
        let side = ((doc.width.max(doc.height) as f32 * k) as u32).clamp(320, 1600);
        let (tx, rx) = sync_channel(8);
        let stop = Arc::new(AtomicBool::new(false));
        let halt = stop.clone();
        self.mo.reel = Some(Reel { key, frames: vec![None; n as usize], done: 0, since: self.ctx.time(), rx, stop, tone: None, ready: false });
        std::thread::spawn(move || {
            let secs = f64::from(doc.motion.as_ref().map_or(0.0, Motion::secs));
            if tx.send(Step::Tone(audio::mix(&doc.audio(), 0.0, secs))).is_err() {
                return;
            }
            for r in [from..n, 0..from] {
                doc.render_motion(&comp, r, &mut |f, p| {
                    let ok = !halt.load(Relaxed) && tx.send(Step::Frame(f, small(&p, side))).is_ok();
                    ctx.request_repaint();
                    ok
                });
            }
        });
    }
    /// Das Bild, das beim Abspielen über der Leinwand liegt.
    pub fn motion_texture(&mut self) -> Option<TextureId> {
        let uid = self.mo.play.as_ref()?.uid;
        let now = self.ctx.time();
        let Some((key, fps, n, loops)) = self.d().filter(|d| d.uid == uid).and_then(|d| d.doc.motion.as_ref().map(|m| ((d.uid, d.hist.current().id), m.fps, m.length, m.loops))) else {
            self.mo.play = None;
            return None;
        };
        if self.mo.reel.as_ref().is_none_or(|r| r.key != key) {
            // Während des Abspielens geändert: neu rechnen
            if let Some(p) = &mut self.mo.play {
                (p.start, p.from) = (None, p.shown.unwrap_or(p.from));
                p._voice = None;
            }
            self.reel_start();
        }
        self.ctx.request_repaint();
        let (r, p) = (self.mo.reel.as_mut()?, self.mo.play.as_mut()?);
        while let Ok(s) = r.rx.try_recv() {
            match s {
                Step::Tone(v) => (r.tone, r.ready, r.since) = (v.map(Arc::new), true, now),
                Step::Frame(f, c) => {
                    if let Some(o) = r.frames.get_mut(f as usize) {
                        *o = Some(Arc::new(c));
                        r.done += 1;
                    }
                }
            }
        }
        if p.start.is_none() {
            // Los geht es, sobald der Rest schneller fertig wird, als er läuft.
            let left = n as usize - r.done;
            let rate = r.done as f64 / (now - r.since).max(0.01);
            let enough = left == 0 || r.done >= 5 && left as f64 / rate.max(0.1) < f64::from(n - p.from) / f64::from(fps) * 0.9;
            if !(r.ready && enough && r.frames[p.from as usize].is_some()) {
                return None;
            }
            p.start = Some(now);
            p._voice = r.tone.as_ref().and_then(|v| voice(v, f64::from(p.from) / f64::from(fps)));
        }
        let at = p.from + ((now - p.start?) * f64::from(fps)) as u32;
        if at >= n {
            if loops == 1 {
                self.mo.play = None;
                self.go_time(n - 1);
                return None;
            }
            (p.start, p.from, p._voice) = (None, 0, None);
            return self.mo.tex.as_ref().map(TextureHandle::id);
        }
        if p.shown != Some(at) {
            if let Some(c) = r.frames[at as usize].clone() {
                match &mut self.mo.tex {
                    Some(t) => t.set(ImageData::Color(c), TextureOptions::LINEAR),
                    None => self.mo.tex = Some(self.ctx.load_texture("motion", ImageData::Color(c), TextureOptions::LINEAR)),
                }
                p.shown = Some(at);
            }
        }
        self.mo.tex.as_ref().map(TextureHandle::id)
    }
    /// Zwiebelhaut über der Leinwand.
    pub fn onion_texture(&mut self) -> Option<TextureId> {
        if !self.mo.onion.on || !self.tl.open || self.mo.playing() || self.tl.playing() {
            return None;
        }
        let d = self.d()?;
        if d.doc.motion.is_none() && !d.doc.animated() {
            return None;
        }
        let o = &self.mo.onion;
        let look = u64::from(o.before) << 40 | u64::from(o.after) << 48 | (o.strength as u64) << 56;
        let key = (d.uid, d.hist.current().id ^ look);
        if let Some((k, rx)) = &self.mo.peel {
            match rx.try_recv() {
                Ok(c) => {
                    self.mo.skin = Some((*k, self.ctx.load_texture("onion", c, TextureOptions::LINEAR)));
                    self.mo.peel = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.mo.peel = None,
                _ => {}
            }
        }
        if self.mo.skin.as_ref().is_some_and(|s| s.0 == key) {
            return self.mo.skin.as_ref().map(|s| s.1.id());
        }
        if self.mo.peel.is_none() {
            let d = self.d()?;
            let (doc, comp, ctx) = (d.hist.now().clone(), d.comp.clone(), self.ctx.clone());
            let (b, a, s) = (self.mo.onion.before, self.mo.onion.after, self.mo.onion.strength / 100.0);
            let (tx, rx) = channel();
            self.mo.peel = Some((key, rx));
            std::thread::spawn(move || {
                let _ = tx.send(small(&doc.onion(&comp, b, a, s), 1600));
                ctx.request_repaint();
            });
        }
        None
    }
    fn wave(&mut self, p: &Path) -> Option<Arc<Vec<u8>>> {
        if let Some((q, rx)) = &self.mo.waves {
            if let Ok(v) = rx.try_recv() {
                self.mo.peaks.insert(q.clone(), v.map(Arc::new));
                self.mo.waves = None;
            }
        }
        if let Some(v) = self.mo.peaks.get(p) {
            return v.clone();
        }
        if self.mo.waves.is_none() {
            let (tx, rx) = channel();
            let (q, ctx) = (p.to_path_buf(), self.ctx.clone());
            self.mo.waves = Some((q.clone(), rx));
            std::thread::spawn(move || {
                let _ = tx.send(audio::peaks(&q));
                ctx.request_repaint();
            });
        }
        None
    }

    pub fn onion_button(&mut self, ui: &mut Ui) {
        let o = &mut self.mo.onion;
        let r = icon_button(ui, Icon::Onion, 24.0, o.on, t("Zwiebelhaut: Nachbarbilder durchscheinen lassen. Rechtsklick für Einstellungen", "Onion skin: show neighboring frames. Right-click for settings"));
        if r.clicked() {
            o.on = !o.on;
        }
        r.context_menu(|ui| {
            ui.set_width(240.0);
            let (mut b, mut a) = (o.before as f32, o.after as f32);
            slider(ui, t("Bilder davor", "Frames before"), &mut b, 0.0..=10.0, "");
            slider(ui, t("Bilder danach", "Frames after"), &mut a, 0.0..=10.0, "");
            slider(ui, t("Deckkraft", "Opacity"), &mut o.strength, 5.0..=100.0, "%");
            (o.before, o.after) = (b.round() as u32, a.round() as u32);
            hint(ui, t("Davor rötlich, danach bläulich.", "Before in red, after in blue."));
        });
    }

    pub fn motion_ui(&mut self, ui: &mut Ui) {
        self.export_tick();
        let Some((doc, active)) = self.d().map(|d| (d.doc.clone(), d.doc.active)) else { return };
        let Some(m) = doc.motion.as_ref() else { return };
        self.motion_bar(ui, &doc, m, active);
        ui.add_space(2.0);
        self.motion_rows(ui, &doc, m, active);
    }
    fn motion_bar(&mut self, ui: &mut Ui, doc: &Document, m: &Motion, active: LayerId) {
        let k = tk();
        let cur = m.cur;
        ui.horizontal(|ui| {
            ui.set_height(28.0);
            ui.add_space(8.0);
            let on = self.mo.playing();
            for (i, tip, to) in [
                (Icon::StepFirst, t("Zum ersten Bild", "First Frame"), 0),
                (Icon::StepBack, t("Voriges Einzelbild", "Previous Frame"), cur.saturating_sub(1)),
                (if on { Icon::Pause } else { Icon::StepPlay }, if on { t("Anhalten", "Stop") } else { t("Abspielen", "Play") }, u32::MAX),
                (Icon::StepNext, t("Nächstes Einzelbild", "Next Frame"), cur + 1),
            ] {
                if icon_button(ui, i, 24.0, on && to == u32::MAX, tip).clicked() {
                    if to == u32::MAX { self.play_motion() } else { self.go_time(to) }
                }
            }
            let once = m.loops == 1;
            if icon_button(ui, Icon::Loops, 24.0, !once, t("Endlos wiederholen", "Loop")).clicked() {
                self.tweak(t("Wiederholung ändern", "Change Looping"), |d| if let Some(m) = &mut d.motion { m.loops = u32::from(!once) });
            }
            let at = self.mo.play.as_ref().and_then(|p| p.shown).unwrap_or(cur);
            ui.add_sized(vec2(64.0, 20.0), Label::new(RichText::new(clock(at, m.fps)).font(semibold(12.5))));
            let wait = self.mo.play.as_ref().is_some_and(|p| p.start.is_none());
            if let Some(r) = self.mo.reel.as_ref().filter(|_| wait) {
                ui.label(RichText::new(format!("{} {} %", t("Rechne Vorschau", "Rendering preview"), r.done * 100 / r.frames.len().max(1))).size(11.5).color(k.muted));
            }
            vline(ui);
            let mut secs = m.secs();
            if ui.add(DragValue::new(&mut secs).range(0.04..=7200.0).speed(0.05).max_decimals(2).suffix(" s").update_while_editing(false)).on_hover_text(t("Dauer der Bewegung", "Duration of the motion")).changed() {
                self.tweak(t("Dauer ändern", "Change Duration"), |d| {
                    if let Some(m) = &mut d.motion {
                        m.length = ((secs * m.fps).round() as u32).max(1);
                        let f = m.cur;
                        d.show_time(f);
                    }
                });
            }
            let mut fps = m.fps;
            if ui.add(DragValue::new(&mut fps).range(1.0..=120.0).speed(0.1).max_decimals(3).suffix(t(" B/s", " fps")).update_while_editing(false)).on_hover_text(t("Bilder je Sekunde. Schlüsselbilder behalten ihre Zeit.", "Frames per second. Keyframes keep their time.")).changed() {
                self.tweak(t("Bildrate ändern", "Change Frame Rate"), |d| set_fps(d, fps));
            }
            vline(ui);
            self.onion_button(ui);
            if icon_button(ui, Icon::Film, 24.0, false, t("Video einfügen", "Add Video")).clicked() {
                self.motion_cmd(Extra::AddVideo);
            }
            if icon_button(ui, Icon::Tone, 24.0, false, t("Ton einfügen", "Add Sound")).clicked() {
                self.motion_cmd(Extra::AddSound);
            }
            let cut = self.mo.tone.is_some() || doc.layer(active).is_some_and(|l| clip_of(l).is_some());
            if ui.add_enabled_ui(cut, |ui| icon_button(ui, Icon::Scissors, 24.0, false, t("Clip an der Marke teilen", "Split Clip at Playhead"))).inner.clicked() {
                self.cut_here();
            }
            vline(ui);
            self.motion_extra(ui, doc, m, active);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(6.0);
                if icon_button(ui, Icon::Close, 22.0, false, t("Zeitleiste schließen", "Close Timeline")).clicked() {
                    self.tl.open = false;
                    self.mo.play = None;
                }
                if let Some(e) = &self.mo.export {
                    if ui.button(t("Abbrechen", "Cancel")).clicked() {
                        e.stop.store(true, Relaxed);
                    }
                    ui.add(ProgressBar::new(e.done.load(Relaxed) as f32 / e.total.max(1) as f32).desired_width(110.0).show_percentage());
                } else if ui.button(t("Als Video …", "As Video…")).clicked() {
                    self.motion_cmd(Extra::ExportFilm);
                }
                let mut z = self.mo.zoom;
                let s = ui.add_sized(vec2(90.0, 18.0), Slider::new(&mut z, 0.0..=30.0).show_value(false)).on_hover_text(t("Zeitleiste vergrößern", "Zoom the timeline"));
                s.widget_info(|| WidgetInfo::slider(true, f64::from(z), t("Zeitleiste vergrößern", "Zoom the timeline")));
                self.mo.zoom = z;
            });
        });
    }
    /// Einstellungen zu Schlüsselbild, Clip oder Ton.
    fn motion_extra(&mut self, ui: &mut Ui, doc: &Document, m: &Motion, active: LayerId) {
        if let Some((id, c, at)) = self.mo.sel {
            let Some(key) = m.track(id, c).and_then(|t| t.keys.iter().find(|x| x.at == at)) else {
                self.mo.sel = None;
                return;
            };
            let (mut e, mut turns) = (key.ease, key.turns);
            let list = Ease::ALL.map(|e| (e, ease_name(e)));
            ui.label(RichText::new(t("Verlauf", "Easing")).size(11.5).color(tk().muted));
            let mut changed = choice(ui, "ease", &mut e, &list, 120.0);
            if c == Channel::Place {
                changed |= ui.add(DragValue::new(&mut turns).range(-50..=50).speed(0.05).prefix("↻ ")).on_hover_text(t("Ganze Umdrehungen bis zum nächsten Schlüsselbild", "Full turns until the next keyframe")).changed();
            }
            if changed {
                self.tweak(t("Verlauf ändern", "Change Easing"), |d| {
                    if let Some(k) = d.motion.as_mut().and_then(|m| m.track_mut(id, c)).and_then(|t| t.keys.iter_mut().find(|k| k.at == at)) {
                        (k.ease, k.turns) = (e, turns);
                    }
                    let f = m.cur;
                    d.show_time(f);
                });
            }
            if icon_button(ui, Icon::Trash, 24.0, false, t("Schlüsselbild löschen", "Delete Keyframe")).clicked() {
                self.mo.sel = None;
                self.edit(t("Schlüsselbild löschen", "Delete Keyframe"), |d, _| d.drop_key(id, c, at));
            }
            return;
        }
        if let Some(i) = self.mo.tone {
            let Some(s) = m.sounds.get(i) else {
                self.mo.tone = None;
                return;
            };
            let mut n = s.clone();
            let mut g = n.gain * 100.0;
            let mut changed = ui.add(DragValue::new(&mut g).range(0.0..=400.0).speed(0.5).max_decimals(0).suffix(" %")).on_hover_text(t("Lautstärke", "Volume")).changed();
            n.gain = g / 100.0;
            for (i, name) in [(0, t("Einblenden in Sekunden", "Fade in, in seconds")), (1, t("Ausblenden in Sekunden", "Fade out, in seconds"))] {
                let max = n.len;
                changed |= ui.add(DragValue::new(&mut n.fade[i]).range(0.0..=max).speed(0.02).max_decimals(2).prefix(if i == 0 { "◢ " } else { "◣ " }).suffix(" s")).on_hover_text(name).changed();
            }
            if changed {
                self.tweak(t("Ton ändern", "Change Sound"), |d| if let Some(s) = d.motion.as_mut().and_then(|m| m.sounds.get_mut(i)) { *s = n });
            }
            if icon_button(ui, Icon::Trash, 24.0, false, t("Ton löschen", "Delete Sound")).clicked() {
                self.mo.tone = None;
                self.edit(t("Ton löschen", "Delete Sound"), |d, _| d.motion.as_mut().is_some_and(|m| i < m.sounds.len() && { m.sounds.remove(i); true }));
            }
            return;
        }
        if let Some(c) = doc.layer(active).and_then(clip_of) {
            let mut n = c.clone();
            let mut v = n.speed * 100.0;
            let mut changed = false;
            if ui.add(DragValue::new(&mut v).range(5.0..=2000.0).speed(1.0).max_decimals(0).suffix(" %").update_while_editing(false)).on_hover_text(t("Geschwindigkeit des Videos", "Speed of the video")).changed() {
                let old = n.speed;
                n.speed = v / 100.0;
                n.len = ((n.len as f32 * old / n.speed).round() as u32).clamp(1, n.rest(m.fps));
                changed = true;
            }
            if n.sound {
                let mut g = n.gain * 100.0;
                changed |= ui.add(DragValue::new(&mut g).range(0.0..=400.0).speed(0.5).max_decimals(0).prefix("♪ ").suffix(" %")).on_hover_text(t("Lautstärke des Videos", "Volume of the video")).changed();
                n.gain = g / 100.0;
            }
            if changed {
                let f = m.cur;
                self.tweak(t("Videoclip ändern", "Change Video Clip"), |d| {
                    if let Some(c) = clip_mut(d, active) {
                        *c = n;
                    }
                    d.show_time(f);
                });
            }
            return;
        }
        hint(ui, t("Stoppuhr an einer Ebene einschalten, Marke verschieben, Ebene ändern: Das Schlüsselbild entsteht von selbst.", "Turn on a layer's stopwatch, move the playhead, change the layer: the keyframe creates itself."));
    }

    fn motion_rows(&mut self, ui: &mut Ui, doc: &Document, m: &Motion, active: LayerId) {
        let k = tk();
        let full = ui.available_rect_before_wrap();
        let wide = (full.width() - HEAD - 24.0).max(50.0);
        let fit = wide / m.length.max(1) as f32;
        // Der Regler geht von „alles sichtbar“ bis 30 Punkte je Einzelbild.
        let z = if self.mo.zoom <= 0.01 { fit } else { fit + (30f32.max(fit) - fit) * (self.mo.zoom / 30.0).powi(2) };
        let area = Rect::from_min_max(pos2(full.min.x + HEAD, full.min.y), full.max);
        let max = (m.length as f32 * z - wide).max(0.0);
        if ui.rect_contains_pointer(area) {
            let d = ui.input(|i| i.smooth_scroll_delta().x + if i.modifiers.shift { i.smooth_scroll_delta().y } else { 0.0 });
            self.mo.left -= d;
        }
        if let Some(f) = self.mo.play.as_ref().and_then(|p| p.shown) {
            let x = f as f32 * z;
            if x < self.mo.left || x > self.mo.left + wide {
                self.mo.left = x - 20.0;
            }
        }
        self.mo.left = self.mo.left.clamp(0.0, max);
        let left = area.min.x + 8.0 - self.mo.left;
        let sx = move |f: f32| left + (f + 0.5) * z;
        let fx = move |x: f32| ((x - left) / z).floor().clamp(0.0, m.length.saturating_sub(1) as f32) as u32;
        let shown = self.mo.play.as_ref().and_then(|p| p.shown).unwrap_or(m.cur);

        // Lineal
        let (_, ruler) = ui.allocate_exact_size(vec2(full.width(), 20.0), Sense::hover());
        let rr = Rect::from_min_max(pos2(area.min.x, ruler.rect.min.y), ruler.rect.max);
        let rs = ui.interact(rr, ui.scope_id().with("ruler"), Sense::click_and_drag());
        rs.widget_info(|| WidgetInfo::labeled(Role::Slider, true, t("Zeitlineal", "Time Ruler")));
        let p = ui.painter().with_clip_rect(rr);
        p.rect_filled(rr, 0.0, k.panel3);
        let step = [1.0, 2.0, 5.0, 10.0].into_iter().map(|v: f32| v).chain([0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0, 300.0, 600.0].into_iter().map(|s| (s * m.fps).round())).filter(|s| *s >= 1.0 && s * z >= 46.0).fold(f32::MAX, f32::min).min(m.length as f32);
        let mut f = (self.mo.left / z / step).floor() * step;
        while sx(f) < rr.max.x && f <= m.length as f32 {
            p.vline(sx(f), Rangef::new(rr.max.y - 6.0, rr.max.y), Stroke::new(1.0, k.muted));
            p.text(pos2(sx(f) + 3.0, rr.center().y), Align2::LEFT_CENTER, clock(f as u32, m.fps), FontId::proportional(10.0), k.muted);
            f += step;
        }
        if let Some(q) = rs.interact_pointer_pos().filter(|_| rs.dragged() || rs.clicked()) {
            self.mo.play = None;
            self.go_time(fx(q.x));
        }

        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let mut rows: Vec<(&Layer, usize)> = vec![];
            fn walk<'a>(v: &'a [Layer], deep: usize, out: &mut Vec<(&'a Layer, usize)>) {
                for l in v.iter().rev() {
                    out.push((l, deep));
                    if let LayerKind::Group { children, open: true } = &l.kind {
                        walk(children, deep + 1, out);
                    }
                }
            }
            walk(&doc.layers, 0, &mut rows);
            for (l, deep) in rows {
                self.motion_layer(ui, l, deep, m, active, &sx, z, area);
            }
            for i in 0..m.sounds.len() {
                self.motion_sound(ui, i, m, left, z, area);
            }
            // Anfassen endet immer hier, auch außerhalb der Zeilen.
            if ui.input(|i| i.pointer.any_released()) {
                self.mo.grip = None;
            }
        });
        let p = ui.painter().with_clip_rect(Rect::from_min_max(area.min, full.max));
        let end = left + m.length as f32 * z;
        p.rect_filled(Rect::from_min_max(pos2(end, rr.min.y), full.max), 0.0, k.bg.gamma_multiply(0.5));
        let x = sx(shown as f32);
        p.vline(x, Rangef::new(rr.min.y, full.max.y), Stroke::new(1.5, k.accent));
        p.add(Shape::convex_polygon(vec![pos2(x - 5.0, rr.min.y), pos2(x + 5.0, rr.min.y), pos2(x + 5.0, rr.min.y + 7.0), pos2(x, rr.min.y + 13.0), pos2(x - 5.0, rr.min.y + 7.0)], k.accent, Stroke::NONE));
    }
    #[allow(clippy::too_many_arguments)]
    fn motion_layer(&mut self, ui: &mut Ui, l: &Layer, deep: usize, m: &Motion, active: LayerId, sx: &dyn Fn(f32) -> f32, z: f32, area: Rect) {
        let k = tk();
        let id = l.id;
        let list = channels(l);
        let open = self.mo.open.contains(&id);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
        if !ui.is_rect_visible(r) && !open {
            return;
        }
        let name = Rect::from_min_size(r.min, vec2(HEAD, ROW));
        let ns = ui.interact(name, ui.scope_id().with(("mo-layer", id)), Sense::click());
        ns.widget_info(|| WidgetInfo::selected(Role::ListItem, true, id == active, format!("{}: {}", t("Spur", "Track"), l.name)));
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        p.rect_filled(name, 0.0, if id == active { k.soft } else { k.panel2 });
        let x = name.min.x + 6.0 + deep as f32 * 12.0;
        let arrow = Rect::from_center_size(pos2(x + 7.0, r.center().y), Vec2::splat(12.0));
        crate::icons::paint(&p, arrow, if open { Icon::Down } else { Icon::Right }, k.muted);
        p.with_clip_rect(name.intersect(p.clip_rect())).text(pos2(x + 18.0, r.center().y), Align2::LEFT_CENTER, &l.name, FontId::proportional(12.0), if l.visible { k.text } else { k.muted });
        if ns.clicked() {
            (self.mo.sel, self.mo.tone) = (None, None);
            if open { _ = self.mo.open.remove(&id) } else { _ = self.mo.open.insert(id) }
            if id != active {
                self.pick_layer(id);
            }
        }
        let track = Rect::from_min_max(pos2(area.min.x, r.min.y), r.max);
        let p = ui.painter().with_clip_rect(track.intersect(ui.clip_rect()));
        p.rect_filled(track, 0.0, k.panel3.gamma_multiply(if id == active { 1.0 } else { 0.6 }));
        if let Some(c) = clip_of(l) {
            let bar = Rect::from_min_max(pos2(sx(c.at as f32 - 0.5), r.min.y + 2.0), pos2(sx(c.at as f32 + c.len as f32 - 0.5), r.max.y - 2.0));
            let wave = if c.sound { self.wave(&c.path) } else { None };
            draw_bar(&p, bar, k.accent2.gamma_multiply(0.45), wave.as_deref().map(|w| (w.as_slice(), c.from, c.speed / m.fps / z)), &format!("▶ {}", file_name(&c.path)), k.text);
            let g = self.bar_grip(ui, bar, track, ("mo-clip", id), id == active);
            if g.1 {
                (self.mo.sel, self.mo.tone) = (None, None);
                if id != active {
                    self.pick_layer(id);
                }
            }
            if let Some((side, dx)) = g.0 {
                let Grip::Clip(_, from) = self.mo.grip.get_or_insert_with(|| Grip::Clip(side, Box::new(c.clone()))) else { return };
                let new = drag_clip(from, side, (dx / z).round() as i64, m.fps);
                if (new.at, new.len, new.from) != (c.at, c.len, c.from) {
                    let f = m.cur;
                    self.tweak(t("Videoclip verschieben", "Move Video Clip"), |d| {
                        if let Some(c) = clip_mut(d, id) {
                            *c = new;
                        }
                        d.show_time(f);
                    });
                }
            }
        } else if !open {
            // Alle Schlüsselbilder der Ebene auf einen Blick
            let mut at: Vec<u32> = m.tracks.iter().filter(|t| t.layer == id).flat_map(|t| t.keys.iter().map(|k| k.at)).collect();
            at.sort_unstable();
            at.dedup();
            for f in at {
                diamond(&p, pos2(sx(f as f32), r.center().y), 3.5, k.muted, false);
            }
        }
        if !open {
            return;
        }
        for c in list {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW - 3.0), Sense::hover());
            let name = Rect::from_min_size(r.min, vec2(HEAD, r.height()));
            let label = channel_name(c, l);
            let tr = m.track(id, c);
            ui.painter().rect_filled(name, 0.0, k.panel2.gamma_multiply(0.7));
            let watch = Rect::from_center_size(pos2(x + 25.0, r.center().y), Vec2::splat(18.0));
            let ws = ui.interact(watch, ui.scope_id().with(("mo-watch", id, c as u8)), Sense::click()).on_hover_text(t("Eigenschaft bewegen: an oder aus", "Animate this property: on or off"));
            ws.widget_info(|| WidgetInfo::selected(Role::Button, true, tr.is_some(), format!("{label} {} {}", t("bewegen:", "animate:"), l.name)));
            crate::icons::paint(ui.painter(), watch.shrink(2.0), Icon::Stopwatch, if tr.is_some() { k.accent } else if ws.hovered() { k.text } else { k.muted });
            ui.painter().text(pos2(x + 40.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(11.5), if tr.is_some() { k.text } else { k.muted });
            if ws.clicked() {
                self.mo.sel = None;
                self.edit(t("Spur umschalten", "Toggle Track"), |d, _| d.toggle_track(id, c));
            }
            let track = Rect::from_min_max(pos2(area.min.x, r.min.y), r.max);
            let p = ui.painter().with_clip_rect(track.intersect(ui.clip_rect()));
            p.rect_filled(track, 0.0, k.panel3.gamma_multiply(0.5));
            let Some(tr) = tr else { continue };
            // Vor, hier, zurück
            let has = tr.keys.iter().any(|x| x.at == m.cur);
            let prev = tr.keys.iter().rev().find(|x| x.at < m.cur).map(|x| x.at);
            let next = tr.keys.iter().find(|x| x.at > m.cur).map(|x| x.at);
            for (dx, what, tip) in [(48.0, 0, t("Voriges Schlüsselbild", "Previous Keyframe")), (32.0, 1, if has { t("Schlüsselbild löschen", "Delete Keyframe") } else { t("Schlüsselbild setzen", "Set Keyframe") }), (16.0, 2, t("Nächstes Schlüsselbild", "Next Keyframe"))] {
                let b = Rect::from_center_size(pos2(name.max.x - dx, r.center().y), Vec2::splat(15.0));
                let s = ui.interact(b, ui.scope_id().with(("mo-nav", id, c as u8, what)), Sense::click()).on_hover_text(tip);
                s.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{tip}: {label}, {}", l.name)));
                let col = if s.hovered() { k.text } else { k.muted };
                match what {
                    0 => crate::icons::paint(ui.painter(), b.shrink(2.0), Icon::StepBack, col),
                    1 => diamond(ui.painter(), b.center(), 4.5, if has { k.accent } else { col }, !has),
                    _ => crate::icons::paint(ui.painter(), b.shrink(2.0), Icon::Right, col),
                }
                if s.clicked() {
                    match what {
                        0 => prev.into_iter().for_each(|f| self.go_time(f)),
                        2 => next.into_iter().for_each(|f| self.go_time(f)),
                        _ => {
                            let f = m.cur;
                            self.edit(tip, |d, _| if has { d.drop_key(id, c, f) } else { d.set_key(id, c) });
                        }
                    }
                }
            }
            for w in tr.keys.windows(2) {
                p.line_segment([pos2(sx(w[0].at as f32), r.center().y), pos2(sx(w[1].at as f32), r.center().y)], Stroke::new(if w[0].ease == Ease::Hold { 0.7 } else { 2.0 }, k.accent.gamma_multiply(0.5)));
            }
            for x in &tr.keys {
                let c0 = pos2(sx(x.at as f32), r.center().y);
                let hit = Rect::from_center_size(c0, vec2(13.0, r.height())).intersect(track);
                if hit.width() <= 0.0 {
                    continue;
                }
                let me: Key = (id, c, x.at);
                // Beim Ziehen behält das Schlüsselbild seinen Griff, auch wenn es unter der Maus den Platz wechselt.
                let tag = match &self.mo.grip {
                    Some(Grip::Key(k, from)) if *k == me => *from,
                    _ => x.at,
                };
                let s = ui.interact(hit, ui.scope_id().with(("mo-key", id, c as u8, tag)), Sense::click_and_drag());
                s.widget_info(|| WidgetInfo::selected(Role::Button, true, self.mo.sel == Some(me), format!("{} {} {}", t("Schlüsselbild", "Keyframe"), label, clock(x.at, m.fps))));
                diamond(&p, c0, 5.5, if self.mo.sel == Some(me) { k.text } else { k.accent }, false);
                if s.double_clicked() {
                    self.go_time(x.at);
                } else if s.clicked() || s.drag_started() {
                    (self.mo.sel, self.mo.tone) = (Some(me), None);
                    if id != active {
                        self.pick_layer(id);
                    }
                    if s.drag_started() {
                        self.mo.grip = Some(Grip::Key(me, x.at));
                    }
                }
                if let (true, Some(q), Some(Grip::Key(_, from))) = (s.dragged(), s.interact_pointer_pos(), &self.mo.grip) {
                    let from = *from;
                    let to = (((q.x - sx(0.0)) / z).round().max(0.0) as u32).min(m.length.saturating_sub(1));
                    if to != x.at && !tr.keys.iter().any(|k| k.at == to) {
                        self.tweak(t("Schlüsselbild verschieben", "Move Keyframe"), |d| _ = d.move_key(id, c, x.at, to));
                        self.mo.sel = Some((id, c, to));
                        self.mo.grip = Some(Grip::Key((id, c, to), from));
                    }
                }
            }
        }
    }
    /// Anfassen eines Balkens: Seite und Weg der Maus seit dem Anfassen, und ob er gewählt wurde.
    fn bar_grip(&mut self, ui: &Ui, bar: Rect, track: Rect, id: impl std::hash::Hash + std::fmt::Debug, on: bool) -> (Option<(i8, f32)>, bool) {
        let hit = bar.intersect(track).intersect(ui.clip_rect());
        if !hit.is_positive() {
            return (None, false);
        }
        let s = ui.interact(hit, ui.scope_id().with(id), Sense::click_and_drag());
        let side = |x: f32| if bar.width() > 24.0 && x < bar.min.x + 7.0 { -1 } else if bar.width() > 24.0 && x > bar.max.x - 7.0 { 1 } else { 0 };
        if let Some(q) = s.hover_pos() {
            ui.ctx().set_cursor_icon(if side(q.x) == 0 { CursorIcon::Grab } else { CursorIcon::ResizeHorizontal });
        }
        let k = tk();
        if on {
            ui.painter().with_clip_rect(track.intersect(ui.clip_rect())).rect_stroke(bar, 3.0, Stroke::new(1.5, k.accent), StrokeKind::Inside);
        }
        // Gerechnet wird ab der Stelle, an der die Maus gedrückt wurde; danach zählt nur noch der Weg.
        let drag = s.dragged().then(|| ui.input(|i| Some((i.pointer.press_origin()?.x, i.pointer.latest_pos()?.x)))).flatten();
        let started = match &self.mo.grip {
            Some(Grip::Clip(s, _) | Grip::Sound(s, _)) => Some(*s),
            _ => None,
        };
        (drag.map(|(a, b)| (started.unwrap_or_else(|| side(a)), b - a)), s.clicked() || s.drag_started())
    }
    fn motion_sound(&mut self, ui: &mut Ui, i: usize, m: &Motion, left: f32, z: f32, area: Rect) {
        let k = tk();
        let s = &m.sounds[i];
        let on = self.mo.tone == Some(i);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW + 8.0), Sense::hover());
        let name = Rect::from_min_size(r.min, vec2(HEAD, r.height()));
        let ns = ui.interact(name, ui.scope_id().with(("mo-sound", i)), Sense::click());
        ns.widget_info(|| WidgetInfo::selected(Role::ListItem, true, on, format!("{}: {}", t("Ton", "Sound"), s.name)));
        ui.painter().rect_filled(name, 0.0, if on { k.soft } else { k.panel2 });
        let speaker = Rect::from_center_size(pos2(name.min.x + 14.0, r.center().y), Vec2::splat(18.0));
        let ms = ui.interact(speaker, ui.scope_id().with(("mo-mute", i)), Sense::click()).on_hover_text(t("Ton an oder aus", "Sound on or off"));
        ms.widget_info(|| WidgetInfo::selected(Role::Button, true, !s.mute, format!("{}: {}", t("Ton an oder aus", "Sound on or off"), s.name)));
        crate::icons::paint(ui.painter(), speaker.shrink(2.0), if s.mute { Icon::Mute } else { Icon::Tone }, if s.mute { k.muted } else { k.accent });
        ui.painter().with_clip_rect(name.intersect(ui.clip_rect())).text(pos2(name.min.x + 28.0, r.center().y), Align2::LEFT_CENTER, &s.name, FontId::proportional(12.0), if s.mute { k.muted } else { k.text });
        if ms.clicked() {
            self.edit(t("Ton an oder aus", "Sound on or off"), |d, _| d.motion.as_mut().and_then(|m| m.sounds.get_mut(i)).map(|s| s.mute = !s.mute).is_some());
        } else if ns.clicked() {
            (self.mo.tone, self.mo.sel) = (Some(i), None);
        }
        let track = Rect::from_min_max(pos2(area.min.x, r.min.y), r.max);
        let p = ui.painter().with_clip_rect(track.intersect(ui.clip_rect()));
        p.rect_filled(track, 0.0, k.panel3.gamma_multiply(0.6));
        let at = |t: f32| left + t * m.fps * z;
        let bar = Rect::from_min_max(pos2(at(s.at), r.min.y + 2.0), pos2(at(s.at + s.len), r.max.y - 2.0));
        let wave = self.wave(&s.path);
        draw_bar(&p, bar, k.accent.gamma_multiply(if s.mute { 0.15 } else { 0.35 }), wave.as_deref().map(|w| (w.as_slice(), s.from, 1.0 / m.fps / z)), "", k.text);
        for (a, b) in [(s.at, s.at + s.fade[0]), (s.at + s.len, s.at + s.len - s.fade[1])] {
            if a != b {
                p.line_segment([pos2(at(a), bar.max.y), pos2(at(b), bar.min.y)], Stroke::new(1.0, k.text));
            }
        }
        let g = self.bar_grip(ui, bar, track, ("mo-tone", i), on);
        if g.1 {
            (self.mo.tone, self.mo.sel) = (Some(i), None);
        }
        if let Some((side, dx)) = g.0 {
            let Grip::Sound(_, from) = self.mo.grip.get_or_insert_with(|| Grip::Sound(side, Box::new(s.clone()))) else { return };
            let whole = wave.as_ref().map_or(f32::MAX, |w| w.len() as f32 / 50.0);
            let new = drag_sound(from, side, (dx / z).round() / m.fps, whole);
            if new != *s {
                self.tweak(t("Ton verschieben", "Move Sound"), |d| if let Some(s) = d.motion.as_mut().and_then(|m| m.sounds.get_mut(i)) { *s = new });
            }
        }
    }

    pub fn video_ui(&mut self, ui: &mut Ui, a: &mut FilmAsk) -> End {
        let list: Vec<(What, &str)> = Kind::ALL.into_iter().filter(|k| k.works()).map(What::Film).chain([Format::Gif, Format::WebP, Format::Png].map(What::Loop)).chain([What::Stills]).map(|w| (w, w.name())).collect();
        field(ui, "Format", |ui| _ = choice(ui, "film-format", &mut a.what, &list, 250.0));
        slider(ui, t("Skalierung", "Scale"), &mut a.scale, 5.0..=200.0, "%");
        if matches!(a.what, What::Film(k) if k != Kind::ProRes) {
            slider(ui, t("Qualität", "Quality"), &mut a.quality, 0.0..=100.0, "%");
        }
        let Some((fps, n, w, h, tone)) = self.d().and_then(|d| film_size(&d.doc).map(|s| (s.0, s.1, d.doc.width, d.doc.height, !d.doc.audio().is_empty()))) else { return End::Cancel };
        field(ui, t("Einzelbilder", "Frames"), |ui| {
            ui.add(DragValue::new(&mut a.range[0]).range(1..=n));
            ui.label(t("bis", "to"));
            let from = a.range[0];
            ui.add(DragValue::new(&mut a.range[1]).range(from..=n));
        });
        if matches!(a.what, What::Film(_)) {
            ui.add_enabled_ui(tone, |ui| ui.checkbox(&mut a.sound, t("Ton mitnehmen", "Include sound")));
        }
        let k = a.scale / 100.0;
        hint(ui, &format!("{:.0} × {:.0} px, {} {}, {}", w as f32 * k, h as f32 * k, fps, t("Bilder je Sekunde", "frames per second"), clock(a.range[1].saturating_sub(a.range[0]) + 1, fps)));
        if a.what == What::Film(Kind::Hevc) || a.what == What::Film(Kind::H264) {
            hint(ui, t("Dieses Format schreibt dein Betriebssystem. PixelFlop bringt selbst keine lizenzpflichtigen Videoteile mit.", "Your operating system writes this format. PixelFlop itself ships no licensed video components."));
        }
        footer(ui, t("Exportieren …", "Export…"), self.mo.export.is_none())
    }
    pub fn video_done(&mut self, a: FilmAsk) {
        let Some(name) = self.d().map(|d| stem(&d.title)) else { return };
        let ext = a.what.ext();
        let Some(p) = self.picker().add_filter(ext, &[ext]).set_file_name(format!("{name}.{ext}")).save_file().map(|p| with_ext(p, ext)) else {
            self.dialog = Some(Dialog::Ask(Ask::Film(a)));
            return;
        };
        self.export_film(a, p);
    }
    /// Schreibt im Hintergrund; weiterarbeiten geht dabei.
    pub fn export_film(&mut self, a: FilmAsk, p: PathBuf) {
        let Some((doc, comp)) = self.d().map(|d| (d.doc.clone(), d.comp.clone())) else { return };
        let (tx, rx) = channel();
        let (done, stop, ctx) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)), self.ctx.clone());
        self.mo.export = Some(Export { done: done.clone(), total: (a.range[1] + 1).saturating_sub(a.range[0]), stop: stop.clone(), rx });
        self.tl.open = true;
        std::thread::spawn(move || {
            let r = write_film(&doc, &comp, &a, &p, &mut |n| {
                done.store(n, Relaxed);
                ctx.request_repaint();
                !stop.load(Relaxed)
            });
            let _ = tx.send(r.map(|()| p));
            ctx.request_repaint();
        });
    }
    fn pick_layer(&mut self, id: LayerId) {
        self.finish_modes();
        if let Some(d) = self.dm() {
            d.select_layer(id);
        }
    }
    pub fn exporting(&self) -> bool {
        self.mo.export.is_some()
    }
    pub fn export_tick(&mut self) {
        let Some(e) = &self.mo.export else { return };
        let r = match e.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("0".into()),
        };
        self.mo.export = None;
        match r {
            Ok(p) => self.toast(format!("{} {}", t("Exportiert:", "Exported:"), file_name(&p))),
            Err(e) if e.is_empty() => self.toast(t("Export abgebrochen", "Export canceled")),
            Err(e) => self.film_failed(&e),
        }
    }
}
fn set_fps(d: &mut Document, fps: f32) {
    let Some(m) = &mut d.motion else { return };
    let k = fps / m.fps;
    let f = |v: u32| (v as f32 * k).round() as u32;
    m.length = f(m.length).max(1);
    m.cur = f(m.cur).min(m.length - 1);
    for t in &mut m.tracks {
        t.keys.iter_mut().for_each(|k| k.at = f(k.at));
        t.keys.dedup_by_key(|k| k.at);
    }
    m.fps = fps;
    let cur = m.cur;
    let ids: Vec<LayerId> = d.all_layers().iter().filter(|l| clip_of(l).is_some()).map(|l| l.id).collect();
    for id in ids {
        if let Some(c) = clip_mut(d, id) {
            (c.at, c.len) = ((c.at as f32 * k).round() as i32, f(c.len).max(1).min(c.rest(fps)));
        }
    }
    d.show_time(cur);
}
fn voice(v: &[i16], from: f64) -> Option<sound::Playing> {
    let at = ((from * f64::from(audio::RATE)) as usize * 2).min(v.len());
    let p = std::env::temp_dir().join(format!("pixelflop-{}.wav", std::process::id()));
    std::fs::write(&p, audio::wav(&v[at..])).ok()?;
    sound::play(&p)
}
fn diamond(p: &Painter, c: Pos2, r: f32, col: Color32, hollow: bool) {
    let v = vec![c - vec2(0.0, r), c + vec2(r, 0.0), c + vec2(0.0, r), c - vec2(r, 0.0)];
    p.add(if hollow { Shape::closed_line(v, Stroke::new(1.2, col)) } else { Shape::convex_polygon(v, col, Stroke::NONE) });
}
/// Balken mit Wellenform. `wave`: Ausschläge, Beginn in der Datei und Sekunden je Bildpunkt.
fn draw_bar(p: &Painter, r: Rect, col: Color32, wave: Option<(&[u8], f32, f32)>, label: &str, text: Color32) {
    p.rect_filled(r, 3.0, col);
    let seen = r.intersect(p.clip_rect());
    if !seen.is_positive() {
        return;
    }
    if let Some((w, from, per)) = wave {
        let mut x = seen.min.x.floor();
        while x < seen.max.x {
            let at = |x: f32| ((from + (x - r.min.x).max(0.0) * per) * 50.0) as usize;
            let v = w.get(at(x)..(at(x + 1.0).max(at(x) + 1)).min(w.len())).and_then(|v| v.iter().max()).copied().unwrap_or(0);
            let h = f32::from(v) / 255.0 * r.height() * 0.5;
            p.vline(x, Rangef::new(r.center().y - h, r.center().y + h), Stroke::new(1.0, text.gamma_multiply(0.45)));
            x += 1.0;
        }
    }
    p.with_clip_rect(seen).text(pos2(seen.min.x + 8.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(10.5), text);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clips_are_trimmed_within_the_file() {
        let c = Clip { path: "a.mp4".into(), secs: 10.0, fps: 25.0, at: 50, len: 100, from: 1.0, speed: 1.0, gain: 1.0, sound: false, off: false };
        let l = drag_clip(&c, -1, -100, 25.0);
        assert_eq!((l.at, l.len, l.from), (25, 125, 0.0));
        let r = drag_clip(&c, 1, 1000, 25.0);
        assert_eq!((r.at, r.len), (50, 225));
        assert_eq!(drag_clip(&c, -1, 500, 25.0).len, 1);
        assert_eq!(clock(63, 25.0), "0:02.13");
    }
    #[test]
    fn a_new_rate_keeps_the_times() {
        let mut d = Document::new(20, 20, 72.0, Some([255; 4]), "");
        d.start_motion(10.0, 4.0);
        let id = d.active;
        d.show_time(20);
        d.toggle_track(id, Channel::Opacity);
        set_fps(&mut d, 25.0);
        let m = d.motion.unwrap();
        assert_eq!((m.length, m.cur, m.tracks[0].keys[0].at), (100, 50, 50));
    }
}
