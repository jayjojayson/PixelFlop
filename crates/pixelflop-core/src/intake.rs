//! Übernimmt Fotos und Videos von Kamera oder Speicherkarte. Die Quelle bleibt unverändert, vorhandene Dateien
//! werden nie überschrieben, und jede Kopie wird nach dem Schreiben noch einmal gelesen und verglichen.

use crate::meta;
use crate::shelf::{self, Pattern, Photo};
use crate::twins::equal;
use crate::io::{self, raw};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{ErrorKind, Read, Result, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

pub const VIDEO: [&str; 10] = ["mov", "mp4", "m4v", "avi", "mts", "m2ts", "mxf", "3gp", "insv", "braw"];
/// Mehr nimmt ein Durchgang nicht auf, etwa wenn aus Versehen eine ganze Festplatte gewählt ist.
const MOST: usize = 50_000;

/// Ordner nach dem Aufnahmetag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Folders {
    /// Alles in einen Ordner
    Flat,
    Day,
    #[default]
    YearDay,
    YearMonth,
    Tree,
}
impl Folders {
    pub const ALL: [Folders; 5] = [Folders::YearDay, Folders::YearMonth, Folders::Tree, Folders::Day, Folders::Flat];
    pub fn path(self, when: i64) -> PathBuf {
        let [y, m, d, ..] = shelf::date(when);
        match self {
            Folders::Flat => String::new(),
            Folders::Day => format!("{y:04}-{m:02}-{d:02}"),
            Folders::YearDay => format!("{y:04}/{y:04}-{m:02}-{d:02}"),
            Folders::YearMonth => format!("{y:04}/{y:04}-{m:02}"),
            Folders::Tree => format!("{y:04}/{m:02}/{d:02}"),
        }
        .into()
    }
}
/// Wohin und wie übernommen wird; das Programm merkt sich die letzte Wahl.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub to: Option<PathBuf>,
    /// Zweite Sicherung an einem anderen Ort
    pub twice: bool,
    pub backup: Option<PathBuf>,
    pub folders: Folders,
    pub rename: bool,
    pub pattern: Pattern,
    pub videos: bool,
}
impl Default for Rule {
    fn default() -> Self {
        Self { to: None, twice: false, backup: None, folders: Folders::default(), rename: false, pattern: Pattern::default(), videos: true }
    }
}
impl Rule {
    /// Alle Orte, an die kopiert wird.
    pub fn places(&self) -> Vec<&PathBuf> {
        self.to.iter().chain(self.backup.iter().filter(|_| self.twice)).collect()
    }
    /// Quelle und Ziele dürfen nicht ineinander liegen, sonst entstünden Kopien von Kopien.
    pub fn clash(&self, from: &Path) -> bool {
        let full = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.into());
        let inside = |a: &Path, b: &Path| a.starts_with(b) || b.starts_with(a);
        let (from, v) = (full(from), self.places().into_iter().map(|p| full(p)).collect::<Vec<_>>());
        // Zwei Ordner auf demselben Laufwerk sind erlaubt, nur nicht derselbe oder ein Ordner im anderen.
        v.iter().any(|p| inside(p, &from)) || v.len() == 2 && inside(&v[0], &v[1])
    }
}
/// Eine Datei auf der Karte.
#[derive(Clone, Debug)]
pub struct Found {
    pub photo: Photo,
    /// Aufnahmezeit in Ortszeit
    pub when: i64,
    pub video: bool,
}

/// Angeschlossene Karten und Kameras, die sich als Laufwerk zeigen: Name und Ort.
pub fn cards() -> Vec<(String, PathBuf)> {
    let mut roots: Vec<PathBuf> = vec![];
    let below = |d: &Path| subfolders(d);
    if cfg!(target_os = "macos") {
        roots = below(Path::new("/Volumes"));
    } else if cfg!(windows) {
        roots.extend(('D'..='Z').map(|c| PathBuf::from(format!("{c}:\\"))));
    } else {
        for d in ["/media", "/run/media", "/mnt"] {
            for a in below(Path::new(d)) {
                roots.extend(below(&a));
                roots.push(a);
            }
        }
        // Über Kabel angeschlossene Kameras bindet die Arbeitsfläche hier ein.
        for u in below(Path::new("/run/user")) {
            for a in below(&u.join("gvfs")) {
                roots.extend(below(&a));
                roots.push(a);
            }
        }
    }
    roots.into_iter().filter(|r| r.join("DCIM").is_dir()).map(|r| (r.file_name().map_or_else(|| r.display().to_string(), |n| n.to_string_lossy().into_owned()), r)).collect()
}
fn subfolders(d: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir() && !p.is_symlink() && !hidden(p)).collect();
    v.sort();
    v
}
fn hidden(p: &Path) -> bool {
    p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))
}
fn is_video(p: &Path) -> bool {
    VIDEO.contains(&io::extension(p).as_str())
}
/// Fotos und Videos samt Unterordnern. Auf Karten zählen nur die Ordner für Aufnahmen, nicht die Vorschaubilder der Kamera.
pub fn files(from: &Path) -> Vec<PathBuf> {
    let mut todo: Vec<PathBuf> = ["PRIVATE/M4ROOT/CLIP", "PRIVATE/AVCHD/BDMV/STREAM", "DCIM"].map(|d| from.join(d)).into_iter().filter(|d| d.is_dir()).collect();
    if !from.join("DCIM").is_dir() {
        todo = vec![from.into()];
    }
    let mut v = vec![];
    while let Some(d) = todo.pop() {
        let mut here: Vec<PathBuf> = fs::read_dir(&d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file() && !hidden(p) && (is_video(p) || io::OPEN_EXT.contains(&io::extension(p).as_str()))).collect();
        here.sort_by(|a, b| shelf::natural(&a.to_string_lossy(), &b.to_string_lossy()));
        v.extend(here);
        if v.len() > MOST {
            break;
        }
        todo.extend(subfolders(&d).into_iter().rev());
    }
    v
}
/// Liest nur den Anfang jeder Datei, das genügt fast immer für die Aufnahmezeit.
/// `local` macht aus der Zeit einer Datei Ortszeit.
pub fn look(p: PathBuf, local: impl Fn(i64) -> i64) -> Found {
    let mut photo = Photo::new(p);
    let video = is_video(&photo.path);
    if !video {
        let raw = shelf::is_raw(&photo.path);
        let info = |d: &[u8]| std::panic::catch_unwind(|| if raw { raw::info(d) } else { meta::read(d) }).ok().filter(|i| i.shot.as_ref().is_some_and(|s| shelf::seconds(&s.taken).is_some()));
        let mut head = vec![];
        let _ = fs::File::open(&photo.path).and_then(|f| f.take(256 << 10).read_to_end(&mut head));
        let more = raw || matches!(io::extension(&photo.path).as_str(), "heic" | "heif" | "hif" | "avif" | "tif" | "tiff");
        let got = info(&head).or_else(|| (more && photo.size > head.len() as u64).then(|| fs::read(&photo.path).ok()).flatten().and_then(|d| info(&d)));
        photo.facts = got.map(|info| shelf::Facts { info, ..Default::default() });
    }
    let when = photo.shot().and_then(|s| shelf::seconds(&s.taken)).unwrap_or_else(|| local(photo.changed as i64));
    Found { photo, when, video }
}
pub fn scan(from: &Path, local: impl Fn(i64) -> i64 + Sync, stop: impl Fn() -> bool + Sync) -> Vec<Found> {
    let mut v: Vec<Found> = files(from).into_par_iter().filter(|_| !stop()).map(|p| look(p, &local)).collect();
    v.sort_by(|a, b| a.when.cmp(&b.when).then_with(|| shelf::natural(&a.photo.name(), &b.photo.name())));
    v
}
/// Neuer Ort jeder Datei unterhalb des Ziels. RAW und JPEG derselben Aufnahme behalten einen gemeinsamen Namen.
pub fn plan(list: &[Found], r: &Rule) -> Vec<(usize, PathBuf)> {
    let mut nr = r.pattern.start;
    let mut stems: HashMap<PathBuf, String> = HashMap::new();
    list.iter()
        .enumerate()
        .filter(|(_, f)| r.videos || !f.video)
        .map(|(i, f)| {
            let p = &f.photo.path;
            let mut name = p.file_name().unwrap_or_default().to_owned();
            if r.rename {
                let stem = stems.entry(p.with_extension("")).or_insert_with(|| {
                    // Zeit und Datum im Namen folgen derselben Uhr wie der Ordner.
                    let q = Photo { changed: f.when.max(0) as u64, ..f.photo.clone() };
                    let s = r.pattern.fill(&q, nr);
                    nr += 1;
                    if s.is_empty() { p.file_stem().unwrap_or_default().to_string_lossy().into_owned() } else { s }
                });
                name = format!("{stem}{}", p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default()).into();
            }
            (i, r.folders.path(f.when).join(name))
        })
        .collect()
}
/// Ordner der Vorschau mit der Zahl ihrer Dateien.
pub fn outline(plan: &[(usize, PathBuf)]) -> Vec<(PathBuf, usize)> {
    let mut m: BTreeMap<PathBuf, usize> = BTreeMap::new();
    plan.iter().for_each(|(_, p)| *m.entry(p.parent().map(Path::to_path_buf).unwrap_or_default()).or_default() += 1);
    m.into_iter().collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    New(PathBuf),
    /// Dieselbe Datei liegt schon dort.
    Had(PathBuf),
}
/// Kopiert in einen Ort und merkt sich, was dort schon liegt.
pub struct Copier {
    root: PathBuf,
    /// Dateien je Ordner nach ihrer Größe
    have: HashMap<PathBuf, HashMap<u64, Vec<PathBuf>>>,
    nr: usize,
}
impl Copier {
    pub fn new(root: &Path) -> Self {
        Self { root: root.into(), have: HashMap::new(), nr: 0 }
    }
    fn here(&mut self, d: &Path) -> &mut HashMap<u64, Vec<PathBuf>> {
        self.have.entry(d.into()).or_insert_with(|| {
            let mut m: HashMap<u64, Vec<PathBuf>> = HashMap::new();
            for e in fs::read_dir(d).into_iter().flatten().flatten() {
                if let Ok(i) = e.metadata()
                    && i.is_file()
                {
                    m.entry(i.len()).or_default().push(e.path());
                }
            }
            m
        })
    }
    /// Liegt am Ziel vermutlich schon dieselbe Datei? Schaut nur auf Ordner und Größe.
    pub fn likely(&mut self, size: u64, rel: &Path) -> bool {
        let d = self.root.join(rel).parent().map(Path::to_path_buf).unwrap_or_default();
        self.here(&d).contains_key(&size)
    }
    pub fn copy(&mut self, from: &Path, rel: &Path) -> Result<Done> {
        // Ein verschwundenes Laufwerk soll nicht still als neuer Ordner entstehen.
        if !self.root.is_dir() {
            return Err(std::io::Error::new(ErrorKind::NotFound, self.root.display().to_string()));
        }
        let want = self.root.join(rel);
        let dir = want.parent().map(Path::to_path_buf).unwrap_or_default();
        let info = fs::metadata(from)?;
        for p in self.here(&dir).get(&info.len()).cloned().unwrap_or_default() {
            if equal(from, &p).unwrap_or(false) {
                return Ok(Done::Had(p));
            }
        }
        fs::create_dir_all(&dir)?;
        self.nr += 1;
        let tmp = dir.join(format!(".pixelflop-{}-{}.tmp", std::process::id(), self.nr));
        let r = (|| {
            let mut o = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
            let mut i = fs::File::open(from)?;
            let mut b = vec![0; 1 << 20];
            loop {
                match i.read(&mut b)? {
                    0 => break,
                    n => o.write_all(&b[..n])?,
                }
            }
            o.sync_all()?;
            if let Ok(t) = info.modified() {
                let _ = o.set_modified(t);
            }
            drop(o);
            if !equal(from, &tmp)? {
                return Err(std::io::Error::new(ErrorKind::InvalidData, "Kopie ≠ Original"));
            }
            let to = free(&want);
            fs::rename(&tmp, &to)?;
            Ok(to)
        })();
        if r.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        let to = r?;
        self.here(&dir).entry(info.len()).or_default().push(to.clone());
        Ok(Done::New(to))
    }
}
fn free(p: &Path) -> PathBuf {
    let stem = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    std::iter::once(p.to_path_buf()).chain((2..).map(|i| p.with_file_name(format!("{stem}-{i}{ext}")))).find(|p| !p.exists()).unwrap_or_else(|| p.into())
}
/// Begleitdateien mit Bewertungen, die neben einem Foto auf der Karte liegen, und ihr Name neben der Kopie.
pub fn sides(from: &Path, rel: &Path) -> Vec<(PathBuf, PathBuf)> {
    let add = |p: &Path| {
        let mut n = p.as_os_str().to_owned();
        n.push(".xmp");
        PathBuf::from(n)
    };
    let mut seen = HashSet::new();
    [(add(from), add(rel)), (from.with_extension("xmp"), rel.with_extension("xmp")), (from.with_extension("XMP"), rel.with_extension("xmp"))].into_iter().filter(|(a, b)| a.is_file() && seen.insert(b.clone())).collect()
}
/// Zeit einer Datei für Tests und Vorschau.
pub fn set_time(p: &Path, sec: u64) -> Result<()> {
    fs::OpenOptions::new().write(true).open(p)?.set_modified(UNIX_EPOCH + Duration::from_secs(sec))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_without_touching_anything() {
        let d = std::env::temp_dir().join(format!("pixelflop-intake-{}", std::process::id()));
        let card = d.join("KARTE");
        for s in ["DCIM/100CANON", "DCIM/101CANON", "MISC", "PRIVATE/M4ROOT/CLIP", "PRIVATE/M4ROOT/THMBNL"] {
            fs::create_dir_all(card.join(s)).unwrap();
        }
        let day = shelf::seconds("2026:12:24 23:30:00").unwrap() as u64;
        let put = |n: &str, b: &[u8], t: u64| {
            fs::write(card.join(n), b).unwrap();
            set_time(&card.join(n), t).unwrap();
        };
        put("DCIM/100CANON/IMG_0001.JPG", b"eins", day);
        put("DCIM/100CANON/IMG_0001.CR2", b"eins roh", day);
        put("DCIM/100CANON/IMG_0001.xmp", b"<x/>", day);
        // Nach einem Zählerwechsel heißt ein anderes Foto wieder gleich.
        put("DCIM/101CANON/IMG_0001.JPG", b"zwei", day + 60);
        put("DCIM/101CANON/IMG_0002.JPG", b"drei", day + 86400);
        put("DCIM/101CANON/.IMG_0002.JPG", b"nein", day);
        put("MISC/INDEX.JPG", b"nein", day);
        put("PRIVATE/M4ROOT/CLIP/C0001.MP4", b"film", day + 120);
        put("PRIVATE/M4ROOT/THMBNL/C0001T01.JPG", b"nein", day);
        // Eine Stunde Unterschied zur Weltzeit schiebt alles auf den nächsten Tag.
        let v = scan(&card, |t| t + 3600, || false);
        assert_eq!(v.len(), 5);
        assert_eq!(v.iter().filter(|f| f.video).count(), 1);
        let mut r = Rule { to: Some(d.join("ziel")), ..Default::default() };
        let p = plan(&v, &r);
        assert_eq!(outline(&p), [("2026/2026-12-25".into(), 4), ("2026/2026-12-26".into(), 1)]);
        assert_eq!(plan(&v, &Rule { videos: false, ..r.clone() }).len(), 4);
        for (f, s) in [(Folders::Flat, ""), (Folders::Day, "2026-12-25"), (Folders::YearMonth, "2026/2026-12"), (Folders::Tree, "2026/12/25")] {
            assert_eq!(f.path(v[0].when), PathBuf::from(s));
        }
        let mut c = Copier::new(&d.join("ziel"));
        assert!(c.copy(&v[0].photo.path, &p[0].1).is_err(), "ein fehlendes Ziel entsteht nicht von selbst");
        fs::create_dir_all(d.join("ziel/2026/2026-12-25")).unwrap();
        fs::write(d.join("ziel/2026/2026-12-25/C0001.MP4"), b"anderer").unwrap();
        let mut c = Copier::new(&d.join("ziel"));
        let run = |c: &mut Copier, p: &[(usize, PathBuf)]| p.iter().map(|(i, rel)| c.copy(&v[*i].photo.path, rel).unwrap()).filter(|d| matches!(d, Done::New(_))).count();
        assert_eq!(run(&mut c, &p), 5);
        let read = |n: &str| fs::read(d.join("ziel/2026").join(n)).unwrap();
        assert_eq!(read("2026-12-25/C0001.MP4"), b"anderer");
        assert_eq!(read("2026-12-25/C0001-2.MP4"), b"film");
        assert_eq!([read("2026-12-25/IMG_0001.JPG"), read("2026-12-25/IMG_0001-2.JPG")], [b"eins".to_vec(), b"zwei".to_vec()]);
        let t = fs::metadata(d.join("ziel/2026/2026-12-25/IMG_0001.JPG")).unwrap().modified().unwrap();
        assert_eq!(t.duration_since(UNIX_EPOCH).unwrap().as_secs(), day);
        // Ein zweiter Durchgang bringt nichts Neues, auch mit anderen Namen nicht.
        assert_eq!(run(&mut Copier::new(&d.join("ziel")), &p), 0);
        r.rename = true;
        let p = plan(&v, &r);
        assert_eq!(p[0].1.file_stem(), p[1].1.file_stem());
        assert_eq!(p[2].1.file_name().unwrap(), "2026-12-25_0002.JPG");
        assert_eq!(run(&mut Copier::new(&d.join("ziel")), &p), 0);
        assert!(Copier::new(&d.join("ziel")).likely(4, &p[0].1));
        assert_eq!(sides(&card.join("DCIM/100CANON/IMG_0001.JPG"), Path::new("a/N.JPG")).last().unwrap().1, PathBuf::from("a/N.xmp"));
        // Auf der Karte ist alles wie vorher, und nirgends bleiben halbe Kopien.
        assert_eq!(files(&card).len(), 5);
        assert!(fs::read_dir(d.join("ziel/2026/2026-12-25")).unwrap().all(|e| !hidden(&e.unwrap().path())));
        assert!(Rule { to: Some(card.join("DCIM")), ..r.clone() }.clash(&card) && !r.clash(&card));
        assert!(Rule { twice: true, backup: Some(d.join("ziel/2026")), ..r.clone() }.clash(&card));
        fs::remove_dir_all(&d).unwrap();
    }
}
