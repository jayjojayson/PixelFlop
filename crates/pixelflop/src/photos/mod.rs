//! Fotos verwalten: der dritte Bereich neben Bild und 3D. Die Originale bleiben unverändert;
//! Sterne, Farben, Stichwörter und Entwicklung liegen in kleinen Dateien daneben.

pub mod areas;
pub mod ask;
pub mod stock;
pub mod tools;
pub mod view;

use crate::app::App;
use crate::bridge::Stop;
use crate::commands::Cmd;
use crate::files::file_name;
use crate::lang::{de, msg, t};
use crate::more::Extra;
use crate::settings::dirs;
use eframe::egui::*;
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::io::{self, flat, write_atomic};
use pixelflop_core::meta::Side;
use pixelflop_core::output::Preset;
use pixelflop_core::area::{Area, Recipe};
use pixelflop_core::photo;
use pixelflop_core::shelf::{self, Collection, Facts, Filter, Group, Kind, Pattern, Photo, Sort};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};

/// Was der Bereich sich zwischen zwei Starts merkt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhotoSet {
    /// Ordner in der linken Spalte
    pub folders: Vec<PathBuf>,
    pub last: Option<PathBuf>,
    pub sort: Sort,
    pub down: bool,
    /// Breite der Vorschau in Punkten
    pub thumb: f32,
    /// Auch Unterordner zeigen
    pub deep: bool,
    /// Serien auf ihr bestes Bild zusammenlegen
    pub stack: bool,
    /// Längster Abstand innerhalb einer Serie in Sekunden
    pub gap: i64,
    /// Sekunden je Bild in der Diaschau
    pub pause: f32,
    pub pattern: Pattern,
    /// Eigene Ausgabevorgaben
    pub outputs: Vec<Preset>,
    /// Gesicherte Entwicklungen
    pub looks: Vec<(String, Recipe)>,
    /// Letzte Wahl beim Übernehmen von einer Karte
    pub take: pixelflop_core::intake::Rule,
}
impl Default for PhotoSet {
    fn default() -> Self {
        Self { folders: vec![], last: None, sort: Sort::Taken, down: false, thumb: 170.0, deep: false, stack: false, gap: 2, pause: 4.0, pattern: Pattern::default(), outputs: vec![], looks: vec![], take: Default::default() }
    }
}
impl PhotoSet {
    /// Eigene und mitgelieferte Vorgaben; eigene stehen vorn.
    pub fn presets(&self) -> Vec<Preset> {
        self.outputs.iter().cloned().chain(Preset::builtin(de()).into_iter().map(|mut p| {
            p.name = crate::lang::loc(&p.name).into();
            p
        })).collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Place {
    #[default]
    Nothing,
    Folder(PathBuf),
    Collection(usize),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Grid,
    Single,
    Compare,
}
/// Was das Einzelbild von einem bearbeiteten Foto zeigt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Half {
    #[default]
    After,
    Before,
    /// Links das Original, rechts das Bearbeitete, dazwischen eine Linie zum Schieben
    Split,
}
/// Foto, aus dem ein Bild der Bildbearbeitung stammt, und seine schon gespeicherte Fassung.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Origin {
    pub orig: PathBuf,
    pub copy: Option<PathBuf>,
}
enum Undo {
    Marks(Vec<(PathBuf, Option<Side>)>),
    Names(Vec<(PathBuf, PathBuf)>),
}
/// Laufende Diaschau.
pub struct Show {
    pub list: Vec<PathBuf>,
    pub at: usize,
    pub since: f64,
    pub paused: bool,
    /// Vorher gezeigtes Bild, das gerade ausblendet
    pub from: Option<PathBuf>,
}
/// Arbeit an vielen Fotos im Hintergrund.
pub struct Run {
    pub name: &'static str,
    pub done: Arc<AtomicUsize>,
    pub total: Arc<AtomicUsize>,
    pub stop: Stop,
}

#[derive(Default)]
pub struct Photos {
    pub on: bool,
    pub place: Place,
    pub all: Vec<Photo>,
    at: HashMap<PathBuf, usize>,
    pub shown: Vec<usize>,
    /// Auswahl oder Reihenfolge neu berechnen
    stale: bool,
    pub groups: Vec<Group>,
    of: HashMap<PathBuf, usize>,
    /// Geänderte Fassung zu ihrem Original
    pub pairs: HashMap<PathBuf, PathBuf>,
    /// Aufgeklappte Stapel, jeweils das Original
    open: HashSet<PathBuf>,
    /// Gleich zu öffnende Dateien und das Foto, zu dem sie gehören
    hand: Vec<(PathBuf, Origin)>,
    /// Soll nach dem Einlesen markiert sein.
    go: Option<PathBuf>,
    pub half: Half,
    /// Foto, für das `half` gilt, und Platz der Trennlinie von 0 bis 1
    half_of: Option<PathBuf>,
    pub split: f32,
    pub filter: Filter,
    pub sel: Vec<PathBuf>,
    pub cur: Option<PathBuf>,
    pub view: View,
    pub cols: Vec<Collection>,
    loaded: bool,
    subs: Vec<PathBuf>,
    pool: Option<Pool>,
    /// Kleine Bilder mit dem Schlüssel ihrer Entwicklung und der letzten Benutzung
    small: HashMap<PathBuf, (u64, Option<TextureHandle>, u64)>,
    big: VecDeque<(u64, TextureHandle)>,
    starts: HashMap<PathBuf, Vec<f32>>,
    frame: u64,
    undo: Vec<Undo>,
    redo: Vec<Undo>,
    pub clip: Option<Recipe>,
    pub local: areas::Local,
    /// Zuletzt berechnetes großes Bild, damit beim Ziehen nichts flackert: Foto, Schlüssel und Zeitpunkt
    last: Option<(PathBuf, u64, u64)>,
    /// Bei mehreren markierten Fotos wirken die Regler nur auf das aktuelle.
    pub alone: bool,
    /// Regler verschieben die Werte der markierten Fotos, statt überall denselben zu setzen.
    pub shift: bool,
    drag: Option<Drag>,
    /// Kameradatei, deren Startwerte die Regler brauchen.
    need: Option<PathBuf>,
    pub words: String,
    pub zoom: f32,
    pub pan: Vec2,
    pub show: Option<Show>,
    pub run: Option<Run>,
    /// Gefundene Doppel; solange sie da sind, zeigt die Mitte nur sie.
    pub twins: Option<stock::Twins>,
    /// Ordner statt des Papierkorbs, nur für Tests
    pub bin: Option<PathBuf>,
    /// Karten statt der angeschlossenen, nur für Tests
    pub cards: Option<Vec<(String, PathBuf)>>,
    /// Kleine Bilder von Doppeln aus dem ganzen Bestand und ihre letzte Benutzung
    loose: HashMap<PathBuf, (Option<TextureHandle>, u64)>,
    scan: u64,
    pub scanning: bool,
    scroll: bool,
    /// Tastatur bewegt sich um so viele Bilder je Zeile.
    per_row: usize,
}

/// Regler in Bewegung: neue Werte, welche davon anders sind, und die Werte davor, wenn sie alle verschieben.
#[derive(Clone)]
struct Drag {
    v: Vec<f32>,
    which: Vec<usize>,
    from: Option<Vec<f32>>,
    areas: Change,
}
/// Was mit den Bereichen eines Fotos geschieht.
#[derive(Clone, Default)]
enum Change {
    #[default]
    Keep,
    Put(Area),
    Drop(u32),
    /// Ersetzt alle Bereiche
    All(Vec<Area>),
    /// Kommt zu den vorhandenen dazu
    More(Vec<Area>),
}
impl Drag {
    fn on(&self, mut r: Recipe) -> Recipe {
        match &self.areas {
            Change::Keep => {}
            Change::Put(a) => r.put(a.clone()),
            Change::Drop(id) => r.areas.retain(|a| a.id != *id),
            Change::All(v) => r.areas = v.clone(),
            Change::More(v) => v.iter().for_each(|a| r.put(a.clone())),
        }
        let n = &mut r.v;
        let f = pixelflop_core::filters::find("develop");
        for i in self.which.iter().copied() {
            n[i] = match (&self.from, f.as_ref().and_then(|f| f.params.get(i))) {
                (Some(o), Some(p)) => (n[i] + self.v[i] - o[i]).clamp(p.min, p.max),
                _ => self.v[i],
            };
        }
        r
    }
}
/// Regler, die nur zusammen einen Sinn ergeben: Name und Plätze.
pub fn parts() -> [(&'static str, std::ops::Range<usize>); 5] {
    [(t("Weißabgleich", "White Balance"), 0..2), (t("Licht", "Light"), 2..8), (t("Farbe und Zeichnung", "Color and Definition"), 8..11), (t("Schärfe und Rauschen", "Sharpness and Noise"), 11..14), (t("Objektiv", "Lens"), 14..17)]
}
pub fn pictures(dir: &Path, deep: bool) -> Vec<PathBuf> {
    let mut v = crate::actions::images(dir);
    if deep {
        let mut todo = subfolders(dir);
        while let Some(d) = todo.pop() {
            // Eine versehentlich gewählte Festplatte soll nicht alles anhalten.
            if v.len() > 50_000 {
                break;
            }
            v.extend(crate::actions::images(&d));
            todo.extend(subfolders(&d));
        }
    }
    // Die Ebenen einer geänderten Fassung sind kein eigenes Foto.
    let flat: HashSet<PathBuf> = v.iter().filter(|p| shelf::is_copy(p) && !io::is_own(p)).flat_map(|p| [io::OWN, io::OWN_OLD].map(|e| p.with_extension(e))).collect();
    v.retain(|p| !flat.contains(p));
    v
}
fn subfolders(dir: &Path) -> Vec<PathBuf> {
    let ok = |p: &PathBuf| p.is_dir() && !p.is_symlink() && !file_name(p).starts_with('.');
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(ok).collect();
    v.sort_by(|a, b| shelf::natural(&file_name(a), &file_name(b)));
    v
}
fn collections_file() -> Option<PathBuf> {
    dirs().map(|d| d.config.join("collections.json"))
}
/// Fremder Text bleibt außen vor: Zahl zu Datei, Stand, Entwicklung und Größe.
fn key(p: &Path, changed: u64, dev: Option<&Recipe>, side: u32) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    (p, changed, side, dev.map(|r| r.v.iter().map(|v| v.to_bits()).collect::<Vec<_>>())).hash(&mut h);
    if let Some(r) = dev.filter(|r| !r.areas.is_empty()) {
        serde_json::to_string(&r.areas).unwrap_or_default().hash(&mut h);
    }
    h.finish()
}

// ---- Vorschau im Hintergrund ----

const SMALL: u32 = 448;

type Bases = Mutex<VecDeque<(u64, Arc<shelf::Base>)>>;
struct Job {
    path: PathBuf,
    changed: u64,
    dev: Option<Recipe>,
    side: u32,
    key: u64,
    /// Bereich, der rot zu sehen sein soll
    tint: Option<u32>,
    /// Wann das Bild bestellt wurde
    frame: u64,
    /// Zwischenstand beim Ziehen, der nicht auf die Platte gehört.
    live: bool,
}
enum Got {
    Small { path: PathBuf, key: u64, facts: Option<Facts>, img: Option<ColorImage> },
    Big { path: PathBuf, key: u64, frame: u64, img: Option<ColorImage>, start: Option<Vec<f32>> },
}
#[derive(Default)]
struct Queue {
    list: Vec<Job>,
    busy: HashSet<u64>,
    end: bool,
}
struct Pool {
    q: Arc<(Mutex<Queue>, Condvar)>,
    rx: Receiver<Got>,
}
impl Drop for Pool {
    fn drop(&mut self) {
        self.q.0.lock().unwrap_or_else(|e| e.into_inner()).end = true;
        self.q.1.notify_all();
    }
}
fn image(p: &PixelBuf) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([p.w as usize, p.h as usize], &p.data)
}
/// Kleines Bild und Angaben, möglichst aus dem Zwischenspeicher.
pub fn glance(p: &Path, changed: u64, cache: Option<&Path>) -> Option<(Facts, PixelBuf)> {
    let f = cache.map(|c| c.join(format!("{:016x}", key(p, changed, None, SMALL))));
    let kept = f.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| {
        let n = u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize;
        let facts = serde_json::from_slice(b.get(4..4 + n)?).ok()?;
        Some((facts, flat::decode_pixels(b.get(4 + n..)?, "jpg").ok()?.pixels))
    });
    if kept.is_some() {
        return kept;
    }
    let (facts, img) = std::panic::catch_unwind(|| shelf::look(p, SMALL)).ok()?.ok()?;
    if let Some(f) = f {
        let j = serde_json::to_vec(&facts).unwrap_or_default();
        let o = flat::ExportOptions { format: flat::Format::Jpeg, quality: 86, embed: false, ..Default::default() };
        if let Ok(b) = flat::encode(&img, &Default::default(), &o) {
            let _ = write_atomic(&f, &[&(j.len() as u32).to_le_bytes()[..], &j, &b].concat());
        }
    }
    Some((facts, img))
}
/// Hält den Zwischenspeicher klein: Die ältesten Bilder gehen zuerst.
fn sweep(dir: &Path) {
    const MOST: u64 = 400 << 20;
    let mut v: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok().and_then(|m| Some((m.modified().ok()?, m.len(), e.path())))).collect();
    let mut sum: u64 = v.iter().map(|f| f.1).sum();
    if sum > MOST {
        v.sort();
        for (_, n, p) in v {
            let _ = std::fs::remove_file(p);
            sum -= n;
            if sum < MOST * 3 / 4 {
                break;
            }
        }
    }
}
impl Pool {
    fn start(ctx: &Context) -> Pool {
        let q: Arc<(Mutex<Queue>, Condvar)> = Arc::default();
        let (tx, rx) = channel();
        let cache = dirs().map(|d| d.data.join("thumbs"));
        if let Some(c) = cache.clone() {
            let _ = std::fs::create_dir_all(&c);
            std::thread::spawn(move || sweep(&c));
        }
        // Zuletzt gezeigte Grundbilder, damit Regler sofort wirken.
        let bases: Arc<Bases> = Arc::default();
        let n = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8) - 1;
        for i in 0..n {
            let (q, tx, ctx, cache, bases) = (q.clone(), tx.clone(), ctx.clone(), cache.clone(), bases.clone());
            std::thread::spawn(move || {
                loop {
                    let mut g = q.0.lock().unwrap_or_else(|e| e.into_inner());
                    let job = loop {
                        if g.end {
                            return;
                        }
                        // Ein Faden bleibt für große Bilder frei.
                        if let Some(at) = g.list.iter().rposition(|j| i > 0 || j.side > SMALL) {
                            break g.list.remove(at);
                        }
                        g = q.1.wait(g).unwrap_or_else(|e| e.into_inner());
                    };
                    g.busy.insert(job.key);
                    drop(g);
                    let got = work(&job, cache.as_deref(), &bases);
                    q.0.lock().unwrap_or_else(|e| e.into_inner()).busy.remove(&job.key);
                    if tx.send(got).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        let _: Sender<Got> = tx;
        Pool { q, rx }
    }
}
/// Grundbild eines Fotos ohne Entwicklung. Von den großen bleiben vier im Speicher, von den kleinen viele.
fn ground(j: &Job, bases: &Bases) -> Option<Arc<shelf::Base>> {
    let id = key(&j.path, j.changed, None, j.side);
    let have = bases.lock().ok()?.iter().find(|b| b.0 == id).map(|b| b.1.clone());
    if have.is_some() {
        return have;
    }
    let b = Arc::new(std::panic::catch_unwind(|| shelf::base(&j.path, &std::fs::read(&j.path).ok()?, j.side).ok()).ok().flatten()?);
    if let Ok(mut l) = bases.lock() {
        l.push_front((id, b.clone()));
        let (mut big, mut small) = (0, 0);
        l.retain(|b| {
            let n = if b.1.px.w.max(b.1.px.h) > SMALL { &mut big } else { &mut small };
            *n += 1;
            *n <= if b.1.px.w.max(b.1.px.h) > SMALL { 4 } else { 120 }
        });
    }
    Some(b)
}
fn work(j: &Job, cache: Option<&Path>, bases: &Bases) -> Got {
    let safe = |f: &dyn Fn() -> Option<PixelBuf>| std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok().flatten();
    if j.side <= SMALL {
        let (facts, mut img) = glance(&j.path, j.changed, cache).map_or((None, None), |(f, i)| (Some(f), Some(i)));
        if let (Some(v), true, true) = (&j.dev, img.is_some(), j.live) {
            let new = ground(j, bases).and_then(|b| {
                safe(&|| {
                    let mut p = v.develop(&b.px);
                    p.set_depth(8);
                    Some(p)
                })
            });
            img = new.or(img);
        } else if let (Some(v), true) = (&j.dev, img.is_some()) {
            let n = image_name(cache, j.key);
            let old = n.as_ref().and_then(|n| std::fs::read(n).ok()).and_then(|b| flat::decode_pixels(&b, "jpg").ok()).map(|r| r.pixels);
            let new = old.or_else(|| {
                let p = safe(&|| shelf::picture(&j.path, &std::fs::read(&j.path).ok()?, Some(v), SMALL).ok().map(|p| p.0))?;
                if let (Some(n), Ok(b)) = (n, flat::encode(&p, &Default::default(), &flat::ExportOptions { format: flat::Format::Jpeg, quality: 86, embed: false, ..Default::default() })) {
                    let _ = write_atomic(&n, &b);
                }
                Some(p)
            });
            img = new.or(img);
        }
        return Got::Small { path: j.path.clone(), key: j.key, facts, img: img.as_ref().map(image) };
    }
    let mut start = None;
    let img = safe(&|| {
        if j.dev.is_none() {
            return shelf::picture(&j.path, &std::fs::read(&j.path).ok()?, None, j.side).ok().map(|p| p.0);
        }
        None
    });
    let img = img.or_else(|| {
        let b = ground(j, bases)?;
        start = Some(b.start.clone());
        safe(&|| {
            Some(j.dev.clone().unwrap_or_else(|| b.start.clone().into()).show(&b.px, j.tint))
        })
    });
    Got::Big { path: j.path.clone(), key: j.key, frame: j.frame, img: img.as_ref().map(image), start }
}
fn image_name(cache: Option<&Path>, key: u64) -> Option<PathBuf> {
    cache.map(|c| c.join(format!("{key:016x}")))
}

impl Photos {
    pub fn photo(&self, p: &Path) -> Option<&Photo> {
        self.at.get(p).map(|i| &self.all[*i])
    }
    pub fn current(&self) -> Option<&Photo> {
        self.cur.as_deref().and_then(|p| self.photo(p))
    }
    /// Markierte Fotos in der gezeigten Reihenfolge.
    pub fn chosen(&self) -> Vec<PathBuf> {
        let s: HashSet<&PathBuf> = self.sel.iter().collect();
        self.shown.iter().map(|i| &self.all[*i].path).filter(|p| s.contains(p)).cloned().collect()
    }
    /// Markierte Fotos, ohne Markierung alle gezeigten.
    pub fn meant(&self) -> Vec<PathBuf> {
        let c = self.chosen();
        if c.is_empty() { self.shown.iter().map(|i| self.all[*i].path.clone()).collect() } else { c }
    }
    pub fn group(&self, p: &Path) -> Option<&Group> {
        self.of.get(p).map(|i| &self.groups[*i])
    }
    fn set_all(&mut self, v: Vec<Photo>) {
        let old: HashMap<PathBuf, (u64, Facts)> = std::mem::take(&mut self.all).into_iter().filter_map(|p| Some((p.path, (p.changed, p.facts?)))).collect();
        self.all = v;
        for p in &mut self.all {
            if let Some((c, f)) = old.get(&p.path) {
                if *c == p.changed {
                    p.facts = Some(f.clone());
                }
            }
        }
        self.at = self.all.iter().enumerate().map(|(i, p)| (p.path.clone(), i)).collect();
        let at = &self.at;
        self.sel.retain(|p| at.contains_key(p));
        self.cur = self.cur.take().filter(|p| at.contains_key(p));
        self.small.retain(|p, _| at.contains_key(p));
        self.stale = true;
    }
    /// Ordnet und filtert neu.
    pub fn arrange(&mut self, set: &PhotoSet) {
        self.stale = false;
        shelf::sort(&mut self.all, set.sort, set.down);
        self.pairs = shelf::pairs(&self.all);
        shelf::together(&mut self.all, &self.pairs);
        self.at = self.all.iter().enumerate().map(|(i, p)| (p.path.clone(), i)).collect();
        self.groups = shelf::groups(&self.all, set.gap);
        self.of = self.groups.iter().enumerate().flat_map(|(i, g)| g.items.iter().map(move |p| (p.clone(), i))).collect();
        let hidden = |p: &Photo| set.stack && self.of.get(&p.path).is_some_and(|g| self.groups[*g].items[self.groups[*g].best] != p.path);
        self.shown = (0..self.all.len()).filter(|i| self.filter.holds(&self.all[*i], self.of.contains_key(&self.all[*i].path)) && !hidden(&self.all[*i])).collect();
        // Von Original und Fassungen liegt die neueste Fassung oben.
        let mut seen = HashSet::new();
        let top: HashSet<usize> = self.shown.iter().rev().filter(|i| self.stack_of(&self.all[**i].path).is_none_or(|o| self.open.contains(&o) || seen.insert(o))).copied().collect();
        self.shown.retain(|i| top.contains(i));
    }
    /// Original des Stapels, zu dem ein Foto gehört. `None`, wenn es keine geänderte Fassung gibt.
    pub fn stack_of(&self, p: &Path) -> Option<PathBuf> {
        let mut o = self.pairs.get(p);
        while let Some(n) = o.and_then(|o| self.pairs.get(o)) {
            o = Some(n);
        }
        o.cloned().or_else(|| self.pairs.values().any(|o| o == p).then(|| p.to_path_buf()))
    }
    /// Alle Dateien eines Stapels, das Original zuerst.
    pub fn stack(&self, orig: &Path) -> Vec<PathBuf> {
        self.all.iter().map(|p| &p.path).filter(|p| *p == orig || self.stack_of(p).as_deref() == Some(orig)).cloned().collect()
    }
    /// Zu welchem Foto eine gerade geöffnete Datei gehört.
    pub fn handed(&mut self, p: &Path) -> Option<Origin> {
        if let Some(i) = self.hand.iter().position(|h| h.0 == p) {
            return Some(self.hand.swap_remove(i).1);
        }
        // Auch ohne Umweg über „Fotos“ geöffnete Ebenen finden zurück.
        let layers = shelf::is_copy(p) && io::is_own(p);
        let copy = layers.then(|| shelf::flat_of(p)).flatten()?;
        Some(Origin { orig: shelf::origin(&copy)?, copy: Some(copy) })
    }
    pub fn touch(&mut self) {
        self.stale = true;
    }
    fn save_cols(&self) {
        if let (Some(f), Ok(b)) = (collections_file(), serde_json::to_vec_pretty(&self.cols)) {
            let _ = f.parent().map(std::fs::create_dir_all);
            let _ = write_atomic(&f, &b);
        }
    }
    /// Alle Stichwörter mit ihrer Häufigkeit.
    pub fn keywords(&self) -> Vec<(String, usize)> {
        let mut m: std::collections::BTreeMap<String, (String, usize)> = Default::default();
        for p in &self.all {
            for k in p.marks().info.keywords {
                m.entry(k.to_lowercase()).or_insert((k, 0)).1 += 1;
            }
        }
        m.into_values().collect()
    }
    /// Entwicklung, die ein Foto gerade zeigt, auch während die Regler sich bewegen.
    fn look(&self, i: usize) -> (Option<Recipe>, bool) {
        let p = &self.all[i];
        let own = p.side.as_ref().and_then(|s| s.develop.clone());
        let Some(d) = self.drag.as_ref().filter(|_| self.cur.as_ref() == Some(&p.path) || !self.alone && self.sel.contains(&p.path)) else { return (own, false) };
        let start = own.clone().or_else(|| if shelf::is_raw(&p.path) { self.starts.get(&p.path).cloned().map(Recipe::from) } else { Some(vec![0.0; photo::COUNT].into()) });
        match start {
            Some(v) => (Some(d.on(v)), true),
            None => (own, false),
        }
    }
    /// Kleines Bild; fehlt es, kommt es auf die Liste.
    fn small_tex(&mut self, i: usize, want: &mut Vec<Job>) -> Option<TextureId> {
        let (dev, live) = self.look(i);
        let p = &self.all[i];
        let k = key(&p.path, p.changed, dev.as_ref(), SMALL);
        let e = self.small.get_mut(&p.path);
        let fresh = e.as_ref().is_some_and(|e| e.0 == k);
        if !fresh {
            want.push(Job { path: p.path.clone(), changed: p.changed, dev, side: SMALL, key: k, tint: None, frame: self.frame, live });
        }
        let e = e?;
        e.2 = self.frame;
        e.1.as_ref().map(|t| t.id())
    }
    fn failed(&self, p: &Path) -> bool {
        self.small.get(p).is_some_and(|e| e.1.is_none())
    }
    fn sharp_tex(&mut self, i: usize, dev: Option<Recipe>, tint: Option<u32>, live: bool, side: u32, want: &mut Vec<Job>) -> Option<(TextureId, Vec2)> {
        let q = &self.all[i];
        let k = key(&q.path, q.changed, dev.as_ref(), side) ^ tint.map_or(0, |t| (t as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        if let Some(at) = self.big.iter().position(|b| b.0 == k) {
            let b = self.big.remove(at)?;
            let r = (b.1.id(), b.1.resolution_vec2());
            self.big.push_front(b);
            return Some(r);
        }
        want.push(Job { path: q.path.clone(), changed: q.changed, dev, side, key: k, tint, frame: self.frame, live });
        None
    }
    /// Gibt es zu diesem Foto ein Vorher?
    fn edited(&self, p: &Path) -> bool {
        self.pairs.contains_key(p) || self.at.get(p).is_some_and(|i| self.look(*i).0.is_some())
    }
    /// Das Foto, wie es aus der Kamera kam; bei einer geänderten Fassung das Original.
    fn before_tex(&mut self, p: &Path, side: u32, want: &mut Vec<Job>) -> Option<(TextureId, Vec2)> {
        let o = self.stack_of(p).unwrap_or_else(|| p.into());
        let i = *self.at.get(&o)?;
        // Kameradateien beginnen mit den Werten der Aufnahme. So passt das Bild Punkt für Punkt zum entwickelten.
        let start = self.starts.get(&o).filter(|_| shelf::is_raw(&o)).cloned().map(Recipe::from);
        self.sharp_tex(i, start, None, false, side, want)
    }
    /// Großes Bild, solange nötig das kleine.
    fn big_tex(&mut self, p: &Path, side: u32, want: &mut Vec<Job>) -> Option<(TextureId, Vec2, bool)> {
        let i = *self.at.get(p)?;
        let (dev, live) = self.look(i);
        let tint = dev.as_ref().filter(|_| self.view == View::Single).and_then(|r| self.local.tint(r));
        // Während einer Bewegung reicht ein kleineres Bild, dafür folgt es sofort.
        if let Some((id, size)) = self.sharp_tex(i, dev, tint, live, if live { side.min(1024) } else { side }, want) {
            return Some((id, size, true));
        }
        if let Some((id, size)) = self.last.as_ref().filter(|l| self.view == View::Single && l.0 == p).and_then(|l| self.big.iter().find(|b| b.0 == l.1)).map(|b| (b.1.id(), b.1.resolution_vec2())) {
            return Some((id, size, live));
        }
        let id = self.small_tex(i, want)?;
        let e = self.small.get(p)?;
        Some((id, e.1.as_ref()?.resolution_vec2(), false))
    }
    /// Gibt die Wunschliste weiter; der letzte Eintrag kommt zuerst dran.
    fn order(&mut self, mut want: Vec<Job>) {
        want.reverse();
        let Some(p) = &self.pool else { return };
        if let Ok(mut q) = p.q.0.lock() {
            want.retain(|j| !q.busy.contains(&j.key));
            q.list = want;
        }
        p.q.1.notify_all();
    }
    pub fn waiting(&self) -> bool {
        self.scanning || self.stale || self.pool.as_ref().is_some_and(|p| p.q.0.lock().is_ok_and(|q| !q.list.is_empty() || !q.busy.is_empty()))
    }
    fn collect(&mut self, ctx: &Context) {
        self.frame += 1;
        let Some(p) = &self.pool else { return };
        let got: Vec<Got> = p.rx.try_iter().take(64).collect();
        for g in got {
            match g {
                Got::Small { path, key, facts, img } => {
                    let tex = img.map(|i| ctx.load_texture("foto", i, TextureOptions::LINEAR));
                    if self.twins.is_some() {
                        self.loose.insert(path.clone(), (tex.clone(), self.frame));
                    }
                    let Some(i) = self.at.get(&path) else { continue };
                    if self.all[*i].facts.is_none() {
                        self.all[*i].facts = facts;
                        self.stale = true;
                    }
                    self.small.insert(path, (key, tex, self.frame));
                }
                Got::Big { path, key, frame, img, start } => {
                    // Rechnungen überholen sich manchmal; gezeigt wird die zuletzt bestellte.
                    if self.last.as_ref().is_none_or(|l| l.0 != path || l.2 <= frame) {
                        self.last = Some((path.clone(), key, frame));
                    }
                    if let Some(s) = start {
                        self.starts.insert(path, s);
                    }
                    let img = img.unwrap_or_else(|| ColorImage::filled([1, 1], Color32::TRANSPARENT));
                    self.big.push_front((key, ctx.load_texture("foto-gross", img, TextureOptions::LINEAR)));
                }
            }
        }
        self.big.truncate(12);
        if self.twins.is_none() {
            self.loose.clear();
        } else if self.loose.len() > 400 {
            let old = self.frame.saturating_sub(120);
            self.loose.retain(|_, e| e.1 > old);
        }
        if self.small.len() > 600 {
            let old = self.frame.saturating_sub(120);
            self.small.retain(|_, e| e.2 > old || e.1.is_none());
        }
    }
}

impl App {
    pub fn photos_on(&mut self, on: bool) {
        if on && !self.pics.on {
            self.finish_modes();
            self.act = crate::canvas::Act::None;
        }
        self.pics.on = on;
        if !on {
            return;
        }
        if !self.pics.loaded {
            self.pics.loaded = true;
            (self.pics.zoom, self.pics.split) = (1.0, 0.5);
            self.pics.cols = collections_file().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        }
        if self.pics.pool.is_none() {
            self.pics.pool = Some(Pool::start(&self.ctx));
        }
        if self.pics.place == Place::Nothing {
            if let Some(d) = self.set.photo.last.clone().filter(|d| d.is_dir()) {
                self.photo_place(Place::Folder(d));
            }
        }
    }
    pub fn photo_folder(&mut self, d: PathBuf) {
        let d = std::path::absolute(&d).unwrap_or(d);
        self.photos_on(true);
        if !self.set.photo.folders.iter().any(|f| d.starts_with(f)) {
            self.set.photo.folders.push(d.clone());
        }
        self.photo_place(Place::Folder(d));
    }
    pub fn photo_place(&mut self, p: Place) {
        if let Place::Folder(d) = &p {
            self.set.photo.last = Some(d.clone());
            self.set.save();
        }
        if self.pics.place != p {
            self.pics.sel.clear();
            self.pics.cur = None;
            self.pics.view = View::Grid;
            self.pics.undo.clear();
            self.pics.redo.clear();
            self.pics.set_all(vec![]);
        }
        if let Place::Collection(i) = &p {
            if let Some((_, f)) = self.pics.cols.get(*i).and_then(|c| c.rule.as_ref()) {
                self.pics.filter = f.clone();
            }
        }
        self.pics.twins = None;
        self.pics.place = p;
        self.photo_reload();
    }
    /// Liest den Ordner oder die Sammlung neu ein.
    pub fn photo_reload(&mut self) {
        let deep = self.set.photo.deep;
        let (folders, files) = match &self.pics.place {
            Place::Nothing => return,
            Place::Folder(d) => (vec![d.clone()], vec![]),
            Place::Collection(i) => match self.pics.cols.get(*i) {
                Some(Collection { rule: Some((f, _)), .. }) => (f.clone(), vec![]),
                Some(c) => (vec![], c.files.clone()),
                None => return,
            },
        };
        let smart = matches!(self.pics.place, Place::Collection(_));
        self.pics.scan += 1;
        self.pics.scanning = true;
        let scan = self.pics.scan;
        let home = folders.first().cloned().filter(|_| !smart);
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let mut seen = HashSet::new();
            let v: Vec<Photo> = folders.iter().flat_map(|d| pictures(d, deep || smart)).chain(files.into_iter().filter(|f| f.is_file())).filter(|p| seen.insert(p.clone())).map(Photo::new).collect();
            let subs = home.map(|d| subfolders(&d)).unwrap_or_default();
            let done: crate::app::Done = Box::new(move |a: &mut App| {
                if a.pics.scan == scan {
                    a.pics.scanning = false;
                    a.pics.subs = subs;
                    a.pics.set_all(v);
                    if let Some(p) = a.pics.go.take().filter(|p| a.pics.at.contains_key(p)) {
                        a.pics.sel = vec![p.clone()];
                        a.pics.cur = Some(p);
                        a.pics.scroll = true;
                    }
                }
            });
            let _ = tx.send((String::new(), done));
            ctx.request_repaint();
        });
    }

    // ---- Marken ----

    /// Ändert die Angaben der Fotos und merkt sich den alten Stand.
    pub fn photo_mark(&mut self, list: &[PathBuf], f: impl Fn(&mut Side)) {
        let mut old = vec![];
        for p in list {
            let Some(i) = self.pics.at.get(p).copied() else { continue };
            let q = &mut self.pics.all[i];
            let mut s = q.marks();
            let was = s.clone();
            f(&mut s);
            if s == was {
                continue;
            }
            s.own = true;
            // Aufnahmedaten stehen im Foto selbst.
            s.info.shot = None;
            if let Err(e) = shelf::set_side(p, &s) {
                let e = format!("{}: {}", file_name(p), msg(e.message(de())));
                self.error(e);
                break;
            }
            old.push((p.clone(), q.side.replace(s)));
        }
        if !old.is_empty() {
            self.pics.undo.push(Undo::Marks(old));
            self.pics.redo.clear();
            self.pics.stale = true;
        }
    }
    pub fn photo_undo(&mut self, back: bool) {
        let Some(u) = (if back { self.pics.undo.pop() } else { self.pics.redo.pop() }) else { return };
        let other = match u {
            Undo::Marks(v) => {
                let mut now = vec![];
                for (p, s) in v {
                    let Some(i) = self.pics.at.get(&p).copied() else { continue };
                    match &s {
                        Some(s) if s.own => _ = shelf::set_side(&p, s),
                        _ => shelf::clear_side(&p),
                    }
                    now.push((p, std::mem::replace(&mut self.pics.all[i].side, s)));
                }
                Undo::Marks(now)
            }
            Undo::Names(v) => {
                let v: Vec<_> = v.into_iter().map(|(a, b)| (b, a)).collect();
                if !self.photo_rename_now(&v) {
                    return;
                }
                Undo::Names(v)
            }
        };
        if back { self.pics.redo.push(other) } else { self.pics.undo.push(other) }
        self.pics.stale = true;
    }
    pub fn photo_steps(&self) -> (bool, bool) {
        (!self.pics.undo.is_empty(), !self.pics.redo.is_empty())
    }
    fn photo_rename_now(&mut self, v: &[(PathBuf, PathBuf)]) -> bool {
        if let Err(e) = shelf::rename(v) {
            self.error(format!("{} {e}", t("Das Umbenennen ist fehlgeschlagen, alle Namen sind wie zuvor.", "Renaming failed, all names are as before.")));
            return false;
        }
        let m: HashMap<&PathBuf, &PathBuf> = v.iter().map(|(a, b)| (a, b)).collect();
        let new = |p: &PathBuf| m.get(p).map_or_else(|| p.clone(), |n| (*n).clone());
        self.pics.all.iter_mut().for_each(|p| p.path = new(&p.path));
        self.pics.sel.iter_mut().for_each(|p| *p = new(p));
        self.pics.cur = self.pics.cur.as_ref().map(new);
        self.pics.small.clear();
        self.pics.cols.iter_mut().for_each(|c| c.renamed(v));
        self.pics.save_cols();
        for u in self.pics.undo.iter_mut().chain(&mut self.pics.redo) {
            if let Undo::Marks(l) = u {
                l.iter_mut().for_each(|(p, _)| *p = new(p));
            }
        }
        for d in &mut self.docs {
            d.path = d.path.as_ref().map(|p| v.iter().find(|l| io::is_own(p) && shelf::is_copy(&l.0) && l.0.with_extension("") == p.with_extension("")).map_or_else(|| new(p), |l| l.1.with_extension(p.extension().unwrap_or_default())));
            if let Some(o) = &mut d.photo {
                (o.orig, o.copy) = (new(&o.orig), o.copy.as_ref().map(new));
            }
        }
        self.pics.open = self.pics.open.iter().map(new).collect();
        self.pics.at = self.pics.all.iter().enumerate().map(|(i, p)| (p.path.clone(), i)).collect();
        self.pics.stale = true;
        true
    }
    pub fn photo_rename(&mut self, v: Vec<(PathBuf, PathBuf)>) {
        let v: Vec<_> = v.into_iter().filter(|(a, b)| a != b).collect();
        if !v.is_empty() && self.photo_rename_now(&v) {
            self.toast(format!("{} {}", v.len(), t("Dateien umbenannt.", "files renamed.")));
            self.pics.undo.push(Undo::Names(v));
            self.pics.redo.clear();
        }
    }

    // ---- Entwicklung ----

    /// Entwicklung, von der die Regler ausgehen. `None`, solange die Rohdaten noch gelesen werden.
    pub fn photo_recipe(&self, p: &Path) -> Option<Recipe> {
        let q = self.pics.photo(p)?;
        if let Some(r) = q.side.as_ref().and_then(|s| s.develop.clone()) {
            return Some(r);
        }
        if shelf::is_raw(p) { self.pics.starts.get(p).cloned().map(Recipe::from) } else { Some(vec![0.0; photo::COUNT].into()) }
    }
    /// Nur die Regler des ganzen Fotos.
    pub fn photo_values(&self, p: &Path) -> Option<Vec<f32>> {
        self.photo_recipe(p).map(|r| r.v)
    }
    /// Überträgt einzelne Regler auf viele Fotos.
    pub fn photo_develop(&mut self, list: Vec<PathBuf>, v: Vec<f32>, which: Vec<usize>) {
        self.photo_change(list, Drag { v, which, from: None, areas: Change::Keep });
    }
    /// Überträgt eine ganze Entwicklung samt Bereichen. Ohne eigene Bereiche bleiben die vorhandenen nur mit `keep`.
    pub fn photo_apply(&mut self, list: Vec<PathBuf>, r: Recipe, keep: bool) {
        let areas = if keep && r.areas.is_empty() { Change::Keep } else { Change::All(r.areas) };
        self.photo_change(list, Drag { v: r.v, which: (0..photo::COUNT).collect(), from: None, areas });
    }
    fn photo_change(&mut self, list: Vec<PathBuf>, d: Drag) {
        if d.v.len() != photo::COUNT || list.is_empty() {
            return;
        }
        let whole = d.which.len() == photo::COUNT && d.from.is_none();
        let known: HashMap<PathBuf, Recipe> = list.iter().filter_map(|p| Some((p.clone(), self.photo_recipe(p)?))).collect();
        if whole || known.len() == list.len() {
            return self.photo_put(&list, &d, &known);
        }
        // Bei Kameradateien ohne eigene Werte hängen die Startwerte von der Aufnahme ab.
        self.spawn(t("Rohdaten lesen", "Reading raw data"), move || {
            let (mut known, mut new) = (known, vec![]);
            for p in &list {
                if !known.contains_key(p) {
                    let b = std::fs::read(p).ok().and_then(|d| shelf::base(p, &d, 1024).ok());
                    known.insert(p.clone(), b.map_or_else(photo::raw_defaults, |b| b.start).into());
                    new.push(p.clone());
                }
            }
            Box::new(move |a: &mut App| {
                a.photo_put(&list, &d, &known);
                a.pics.starts.extend(new.into_iter().filter_map(|p| known.get(&p).map(|r| (p, r.v.clone()))));
            })
        });
    }
    fn photo_put(&mut self, list: &[PathBuf], d: &Drag, known: &HashMap<PathBuf, Recipe>) {
        let done: HashMap<&PathBuf, Recipe> = list
            .iter()
            .map(|p| (p, d.on(known.get(p).cloned().unwrap_or_else(|| d.v.clone().into()))))
            .collect();
        // Jedes Foto bekommt eigene Werte, der Schritt bleibt trotzdem einer.
        let before = self.pics.undo.len();
        for (p, n) in &done {
            let plain = !shelf::is_raw(p) && n.is_plain();
            self.photo_mark(std::slice::from_ref(p), |s| s.develop = (!plain).then(|| n.clone()));
        }
        let all: Vec<_> = self.pics.undo.drain(before.min(self.pics.undo.len())..).filter_map(|u| if let Undo::Marks(v) = u { Some(v) } else { None }).flatten().collect();
        if !all.is_empty() {
            self.pics.undo.push(Undo::Marks(all));
        }
    }

    // ---- Öffnen und Ausgeben ----

    /// Öffnet Fotos zum Bearbeiten, samt ihrer Entwicklung. Eine geänderte Fassung kommt mit ihren Ebenen.
    pub fn photo_edit(&mut self, list: Vec<PathBuf>) {
        self.pics.hand.clear();
        for p in list {
            let dev = self.pics.photo(&p).and_then(|q| q.side.as_ref()).and_then(|s| s.develop.clone());
            let from = match shelf::origin(&p) {
                Some(orig) => Origin { orig, copy: Some(p.clone()) },
                None => Origin { orig: p.clone(), copy: None },
            };
            if let Some(i) = self.docs.iter().position(|d| d.photo.as_ref() == Some(&from) || d.photo.is_none() && d.path.as_ref() == Some(&p)) {
                self.docs[i].photo = Some(from);
                self.finish_modes();
                self.cur = i;
                continue;
            }
            let layers = shelf::layers(&p);
            if from.copy.is_some() && layers.is_file() {
                if dev.is_some() {
                    self.toast(t("Die Entwicklung aus „Fotos“ gilt weiter für dieses Bild und kommt nach dem Speichern wieder dazu.", "The develop settings from Photos still apply to this image and are added again after saving."));
                }
                self.pics.hand.push((layers.clone(), from));
                self.open_path(layers);
                continue;
            }
            match dev.filter(|_| from.copy.is_none() && !shelf::is_raw(&p)) {
                Some(v) => self.spawn(&format!("{} {}", t("Öffne", "Opening"), file_name(&p)), move || crate::photo::open_developed(&p, v, from)),
                None => {
                    self.pics.hand.push((p.clone(), from));
                    self.open_path(p);
                }
            }
        }
        self.photos_on(false);
        self.cad.on = false;
    }
    /// Legt das bearbeitete Foto als eigene Datei neben das Original, dazu eine Datei mit den Ebenen.
    /// `None`, wenn das Bild nicht aus „Fotos“ kommt oder der Ordner fehlt.
    pub fn photo_store(&mut self, i: usize) -> Option<bool> {
        let d = self.docs.get(i)?;
        let from = d.photo.clone().filter(|o| o.orig.parent().is_some_and(Path::is_dir))?;
        let copy = from.copy.clone().unwrap_or_else(|| shelf::copy_name(&from.orig));
        let (layers, ext) = (shelf::layers(&copy), io::extension(&copy));
        let mut doc = d.doc.clone();
        let mut orig = self.pics.photo(&from.orig).cloned().unwrap_or_else(|| Photo::new(from.orig.clone()));
        if let Ok(b) = std::fs::read(&from.orig) {
            let info = if shelf::is_raw(&from.orig) { io::raw::info(&b) } else { pixelflop_core::meta::read(&b) };
            orig.facts.get_or_insert_with(|| Facts { info: info.clone(), ..Default::default() });
            // Aufnahmedaten wandern mit, damit die Fassung neben dem Original einsortiert wird.
            doc.info.fill(info);
        }
        let o = flat::ExportOptions { quality: 95, dpi: doc.dpi, ..Default::default() };
        let r = crate::files::encode_file(&doc, &d.comp, &ext, &o).and_then(|(b, _)| {
            if io::current(&ext) != io::OWN {
                write_atomic(&layers, &io::project::encode(&doc)?)?;
            }
            write_atomic(&copy, &b)
        });
        if let Err(e) = r {
            self.error(format!("{} {}", t("Speichern fehlgeschlagen.", "Saving failed."), msg(e.message(de()))));
            return Some(false);
        }
        // Sterne, Farbe und Stichwörter übernimmt die Fassung nur beim ersten Mal, danach hat sie ihre eigenen.
        if from.copy.is_none() && shelf::side(&copy).is_none() {
            let mut s = Side { develop: None, reject: false, own: true, ..orig.marks() };
            s.info.shot = None;
            if let Err(e) = shelf::set_side(&copy, &s) {
                self.error(format!("{}: {}", file_name(&copy), msg(e.message(de()))));
            }
            let mut changed = false;
            for c in self.pics.cols.iter_mut().filter(|c| c.rule.is_none() && !c.files.contains(&copy)) {
                if let Some(at) = c.files.iter().position(|f| *f == from.orig) {
                    c.files.insert(at + 1, copy.clone());
                    changed = true;
                }
            }
            if changed {
                self.pics.save_cols();
            }
        }
        let d = self.docs.get_mut(i)?;
        d.saved = Some(d.hist.current().id);
        (d.title, d.path) = (file_name(&copy), Some(layers.clone()));
        d.photo = Some(Origin { copy: Some(copy.clone()), ..from });
        let uid = d.uid;
        self.session.forget(uid);
        self.set.add_recent(&layers);
        self.set.save();
        self.keep_history(i);
        self.toast(format!("{} {}", t("In „Fotos“ abgelegt:", "Stored in Photos:"), file_name(&copy)));
        self.pics.go = Some(copy);
        self.photo_reload();
        Some(true)
    }
    /// Speichert das Bild, falls nötig, und zeigt es in „Fotos“.
    fn photo_back(&mut self) {
        let Some(from) = self.d().and_then(|d| d.photo.clone()) else { return };
        if self.d().is_some_and(crate::doc::Doc::dirty) && !self.save(self.cur, false) {
            return;
        }
        let now = self.d().and_then(|d| d.photo.clone()).unwrap_or(from);
        let show = now.copy.unwrap_or(now.orig);
        self.photos_on(true);
        let here = match &self.pics.place {
            Place::Folder(d) => show.parent().is_some_and(|p| p == d || self.set.photo.deep && p.starts_with(d)),
            Place::Collection(_) => self.pics.at.contains_key(&show) || self.pics.pairs.values().any(|o| *o == show),
            Place::Nothing => false,
        };
        if !here {
            if let Some(d) = show.parent() {
                self.photo_folder(d.into());
            }
        }
        self.pics.go = Some(show);
        self.pics.view = View::Single;
        (self.pics.zoom, self.pics.pan) = (1.0, Vec2::ZERO);
        self.photo_reload();
    }
    /// Gibt Fotos mit einer Vorgabe aus.
    pub fn photo_output(&mut self, list: Vec<PathBuf>, preset: Preset, to: Option<PathBuf>, pattern: Pattern) {
        let total = list.len();
        let (done, stop) = (Arc::new(AtomicUsize::new(0)), Stop::default());
        self.pics.run = Some(Run { name: t("Ausgabe", "Output"), done: done.clone(), total: Arc::new(total.into()), stop: stop.clone() });
        self.spawn(t("Ausgabe", "Output"), move || {
            let mut bad = vec![];
            let mut good = 0;
            for (i, p) in list.iter().enumerate() {
                if stop.on() {
                    break;
                }
                let nr = pattern.start + i as u32;
                match write_one(p, &preset, to.as_deref(), &pattern, nr) {
                    Ok(_) => good += 1,
                    Err(e) => bad.push(e),
                }
                done.store(i + 1, Ordering::Relaxed);
            }
            Box::new(move |a: &mut App| {
                a.pics.run = None;
                if !bad.is_empty() {
                    let n = bad.len();
                    bad.truncate(4);
                    a.error(format!("{n} {}\n{}", t("Fotos ließen sich nicht ausgeben:", "photos could not be written:"), bad.join("\n")));
                }
                a.toast(format!("{good} {}", t("Fotos ausgegeben.", "photos written.")));
            })
        });
    }

    // ---- Befehle ----

    /// Gibt an, ob ein allgemeiner Befehl hier schon erledigt ist.
    pub fn pics_takes(&mut self, c: Cmd) -> bool {
        if !self.pics.on {
            return false;
        }
        if self.pics.twins.is_some() && matches!(c, Cmd::Undo | Cmd::Redo | Cmd::SelAll | Cmd::Deselect | Cmd::Copy | Cmd::Paste) {
            return true;
        }
        match c {
            Cmd::Undo | Cmd::Redo => self.photo_undo(c == Cmd::Undo),
            Cmd::Close => self.photos_on(false),
            Cmd::SelAll => self.pics.sel = self.pics.shown.iter().map(|i| self.pics.all[*i].path.clone()).collect(),
            Cmd::Deselect => self.pics.sel.clear(),
            Cmd::ZoomIn | Cmd::ZoomOut => {
                let k = if c == Cmd::ZoomIn { 1.25 } else { 0.8 };
                if self.pics.view == View::Grid { self.set.photo.thumb = (self.set.photo.thumb * k).clamp(90.0, 400.0) } else { self.pics.zoom = (self.pics.zoom * k).clamp(1.0, 32.0) }
            }
            Cmd::Fit => (self.pics.zoom, self.pics.pan) = (1.0, Vec2::ZERO),
            Cmd::Copy => self.pics_cmd(Extra::PicsCopy),
            Cmd::Paste => self.pics_cmd(Extra::PicsPut),
            Cmd::Cut => {}
            c => return c.needs_doc(),
        }
        true
    }
    pub fn pics_cmd(&mut self, x: Extra) {
        if x == Extra::Output {
            return self.output_doc();
        }
        if x == Extra::PicsBack {
            return self.photo_back();
        }
        self.photos_on(true);
        if x != Extra::PicsTwins {
            self.pics.twins = None;
        }
        let sel = self.pics.chosen();
        let few = |a: &mut App| a.toast(t("Dafür erst Fotos markieren.", "Select photos first."));
        match x {
            Extra::PicsFolder => {
                if let Some(d) = rfd::FileDialog::new().set_title(t("Ordner mit Fotos", "Folder with Photos")).pick_folder() {
                    self.photo_folder(d);
                }
            }
            Extra::PicsTwins => self.find_twins(),
            Extra::PicsTake => self.ask_take(),
            Extra::PicsReload => self.photo_reload(),
            Extra::PicsGrid => self.pics.view = View::Grid,
            Extra::PicsSingle => {
                if self.pics.cur.is_none() {
                    self.pics.cur = self.pics.meant().first().cloned();
                }
                self.pics.view = View::Single;
            }
            Extra::PicsCompare => {
                // Ein einzelnes Foto wird mit seiner Serie verglichen.
                if sel.len() < 2 {
                    let cur = self.pics.cur.clone();
                    if let Some(o) = cur.as_ref().and_then(|p| self.pics.stack_of(p)) {
                        self.pics.sel = self.pics.stack(&o);
                    } else if let Some(g) = cur.and_then(|p| self.pics.group(&p).cloned()) {
                        self.pics.sel = g.items;
                    }
                }
                if self.pics.sel.len() < 2 {
                    return self.toast(t("Zum Vergleichen mindestens zwei Fotos markieren.", "Select at least two photos to compare."));
                }
                (self.pics.zoom, self.pics.pan) = (1.0, Vec2::ZERO);
                self.pics.view = View::Compare;
            }
            Extra::PicsShow => {
                let list = if sel.len() > 1 { sel } else { self.pics.shown.iter().map(|i| self.pics.all[*i].path.clone()).collect() };
                if !list.is_empty() {
                    let at = self.pics.cur.as_ref().and_then(|c| list.iter().position(|p| p == c)).unwrap_or(0);
                    self.pics.show = Some(Show { list, at, since: self.ctx.time(), paused: false, from: None });
                }
            }
            Extra::PicsBefore | Extra::PicsSplit => {
                let to = if x == Extra::PicsSplit { Half::Split } else { Half::Before };
                if self.pics.view != View::Single {
                    self.pics_cmd(Extra::PicsSingle);
                    self.pics.half = Half::After;
                }
                if !self.pics.cur.clone().is_some_and(|p| self.pics.edited(&p)) {
                    return self.toast(t("Dieses Foto ist noch nicht bearbeitet.", "This photo has not been edited yet."));
                }
                self.pics.half = if self.pics.half == to { Half::After } else { to };
                self.pics.half_of = self.pics.cur.clone();
            }
            Extra::PicsEdit => self.photo_edit(sel.into_iter().take(20).collect()),
            Extra::PicsRename => self.ask_rename(),
            Extra::PicsOutput => self.ask_output(),
            Extra::PicsCollect => self.ask_collect(),
            Extra::PicsCopy => {
                if let Some(v) = self.pics.cur.clone().and_then(|p| self.photo_recipe(&p)) {
                    self.pics.clip = Some(v);
                    self.toast(t("Entwicklung kopiert. Jetzt andere Fotos markieren und einfügen.", "Develop settings copied. Now select other photos and paste."));
                }
            }
            Extra::PicsPut => {
                let Some(v) = self.pics.clip.clone() else {
                    return self.toast(t("Kopiere zuerst die Entwicklung eines Fotos.", "Copy the develop settings of a photo first."));
                };
                if sel.is_empty() {
                    return few(self);
                }
                self.photo_apply(sel, v, false);
            }
            Extra::PicsPaste => self.ask_paste(),
            Extra::PicsReset => self.photo_mark(&sel, |s| s.develop = None),
            Extra::PicsBest => {
                let inside: HashSet<PathBuf> = self.pics.meant().into_iter().collect();
                self.pics.sel = self.pics.groups.iter().filter(|g| g.items.iter().any(|p| inside.contains(p))).map(|g| g.items[g.best].clone()).collect();
                if self.pics.sel.is_empty() {
                    self.toast(t("Hier sind keine Serien zu erkennen.", "No series were found here."));
                }
            }
            Extra::PicsHdr | Extra::PicsPano => {
                let mut v = sel;
                if v.len() < 2 && x == Extra::PicsHdr {
                    v = self.pics.cur.clone().and_then(|p| self.pics.group(&p).filter(|g| g.kind == Kind::Bracket).map(|g| g.items.clone())).unwrap_or_default();
                }
                if v.len() < 2 {
                    return few(self);
                }
                self.combine_files(v, if x == Extra::PicsHdr { crate::photo::PhotoAsk::Hdr { align: true, ghosts: true } } else { crate::photo::PhotoAsk::Panorama { crop: true } });
            }
            _ => {}
        }
    }
    /// Tasten im Fotobereich.
    pub fn photo_keys(&mut self, ctx: &Context) {
        if ctx.text_edit_focused() {
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        for e in events {
            match e {
                Event::Copy => self.run(Cmd::Copy),
                Event::Paste(_) | Event::PasteImage(_) => self.run(Cmd::Paste),
                _ => {}
            }
            let Event::Key { key, pressed: true, modifiers: m, .. } = e else { continue };
            if self.pics.show.is_some() {
                self.show_key(key);
                continue;
            }
            if self.pics.twins.is_some() {
                // Sterne und Marken gälten hier Fotos, die gerade niemand sieht.
                if key == Key::Escape {
                    self.pics.twins = None;
                }
                if !m.command {
                    continue;
                }
            }
            if self.area_key(key) {
                continue;
            }
            let digit = [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9].iter().position(|k| *k == key);
            if m.command {
                let hit = Cmd::all().into_iter().find(|c| c.shortcut().is_some_and(|(cm, k)| k == key && cm.command && cm.alt == m.alt && cm.shift == m.shift));
                if let Some(c) = hit {
                    self.run(c);
                }
                continue;
            }
            let sel = self.pics.chosen();
            match (key, digit) {
                (_, Some(n)) if n <= 5 => self.photo_mark(&sel, |s| s.info.rating = n as u8),
                (_, Some(n)) => {
                    let n = n as u8 - 5;
                    let same = sel.iter().all(|p| self.pics.photo(p).is_some_and(|q| q.marks().label == n));
                    self.photo_mark(&sel, |s| s.label = if same { 0 } else { n });
                }
                (Key::X, _) => {
                    let all = sel.iter().all(|p| self.pics.photo(p).is_some_and(|q| q.marks().reject));
                    self.photo_mark(&sel, |s| s.reject = !all);
                }
                (Key::ArrowLeft, _) => self.photo_step(-1, m.shift),
                (Key::ArrowRight, _) => self.photo_step(1, m.shift),
                (Key::ArrowUp, _) => self.photo_step(-(self.pics.per_row.max(1) as i32), m.shift),
                (Key::ArrowDown, _) => self.photo_step(self.pics.per_row.max(1) as i32, m.shift),
                (Key::Enter | Key::Space, _) => {
                    let x = if self.pics.view == View::Grid { Extra::PicsSingle } else { Extra::PicsGrid };
                    self.run(Cmd::X(x));
                }
                (Key::E, _) => self.run(Cmd::X(Extra::PicsEdit)),
                (Key::B, _) => self.run(Cmd::X(Extra::PicsBefore)),
                (Key::T, _) => self.run(Cmd::X(Extra::PicsSplit)),
                (Key::C, _) => self.run(Cmd::X(Extra::PicsCompare)),
                (Key::G | Key::Escape, _) => self.run(Cmd::X(Extra::PicsGrid)),
                (Key::S, _) => self.run(Cmd::X(Extra::PicsShow)),
                (Key::F, _) => self.run(Cmd::Fullscreen),
                (Key::F2, _) => self.run(Cmd::X(Extra::Assistant)),
                _ => {}
            }
        }
    }
    fn photo_step(&mut self, by: i32, more: bool) {
        let n = self.pics.shown.len() as i32;
        if n == 0 {
            return;
        }
        let at = self.pics.cur.as_ref().and_then(|c| self.pics.shown.iter().position(|i| self.pics.all[*i].path == *c)).map_or(0, |a| {
            let to = a as i32 + by;
            if by.abs() > 1 && !(0..n).contains(&to) { a as i32 } else { to.clamp(0, n - 1) }
        });
        let p = self.pics.all[self.pics.shown[at as usize]].path.clone();
        if more {
            if !self.pics.sel.contains(&p) {
                self.pics.sel.push(p.clone());
            }
        } else if self.pics.view != View::Compare || !self.pics.sel.contains(&p) {
            self.pics.sel = vec![p.clone()];
        }
        self.pics.cur = Some(p);
        self.pics.scroll = true;
    }
    fn show_key(&mut self, k: Key) {
        let now = self.ctx.time();
        let Some(s) = &mut self.pics.show else { return };
        match k {
            Key::Escape => {
                let p = s.list.get(s.at).cloned();
                self.pics.show = None;
                if let Some(p) = p {
                    self.pics.sel = vec![p.clone()];
                    self.pics.cur = Some(p);
                    self.pics.scroll = true;
                }
            }
            Key::Space => {
                s.paused = !s.paused;
                s.since = now;
            }
            Key::ArrowRight | Key::ArrowLeft => {
                let n = s.list.len();
                s.from = s.list.get(s.at).cloned();
                s.at = if k == Key::ArrowRight { (s.at + 1) % n } else { (s.at + n - 1) % n };
                s.since = now;
            }
            Key::F => self.run(Cmd::Fullscreen),
            _ => {}
        }
    }
}

/// Schreibt ein Foto mit einer Vorgabe; gibt den Ort der neuen Datei zurück.
pub fn write_one(p: &Path, preset: &Preset, to: Option<&Path>, pattern: &Pattern, nr: u32) -> Result<PathBuf, String> {
    let fail = |e: io::Error| format!("{}: {}", file_name(p), msg(e.message(de())));
    let mut q = Photo::new(p.into());
    let data = std::fs::read(p).map_err(|e| fail(e.into()))?;
    let info = if shelf::is_raw(p) { io::raw::info(&data) } else { pixelflop_core::meta::read(&data) };
    drop(data);
    q.facts = Some(Facts { info, ..Default::default() });
    let logo = logo(preset)?;
    let (px, setup, dpi) = shelf::finished(p, q.side.as_ref()).map_err(fail)?;
    let b = preset.encode(&px, &setup, dpi, &q.marks().info, logo.as_ref()).map_err(fail)?;
    let dir = to.map(Path::to_path_buf).or_else(|| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let f = crate::actions::free_name(&dir, &pattern.fill(&q, nr), preset.format.ext());
    write_atomic(&f, &b).map_err(|e| format!("{}: {}", f.display(), msg(e.message(de()))))?;
    Ok(f)
}
/// Bild des Wasserzeichens, falls die Vorgabe eines hat.
pub fn logo(p: &Preset) -> Result<Option<PixelBuf>, String> {
    let Some(f) = p.mark.as_ref().and_then(|m| m.image.as_ref()) else { return Ok(None) };
    let bad = |e: io::Error| format!("{}: {}", file_name(f), msg(e.message(de())));
    let d = std::fs::read(f).map_err(|e| bad(e.into()))?;
    shelf::picture(f, &d, None, 4096).map(|p| Some(p.0)).map_err(bad)
}
