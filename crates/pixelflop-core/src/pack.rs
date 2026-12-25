//! Gepackte Pixel für das Protokoll.
//!
//! Ein Bild wird in Kacheln zerlegt, jede Kachel liegt gepackt und nur einmal vor, egal in wie vielen Schritten
//! sie vorkommt. Ein Pinselstrich in einem großen Bild kostet deshalb nur die Kacheln, die er berührt hat. Werden
//! es zu viele, wandern neue Kacheln auf die Festplatte.

use crate::buffer::{Mask, PixelBuf};
use crate::swap;
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use xxhash_rust::xxh3::xxh3_128;

const SIDE: usize = 256;
/// So viele gepackte Kacheln bleiben im Arbeitsspeicher.
const KEEP: usize = 128 << 20;
/// Größe einer Datei mit ausgelagerten Kacheln.
const SEGMENT: u64 = 256 << 20;

static RAM: AtomicUsize = AtomicUsize::new(0);
static BROKEN: AtomicBool = AtomicBool::new(false);

/// Ließ sich seit dem letzten Aufruf eine Kachel nicht mehr lesen?
pub fn broken() -> bool {
    BROKEN.swap(false, Relaxed)
}

/// Datei, in der Kacheln hintereinander liegen.
pub(crate) struct Segment(Mutex<File>);
impl Segment {
    pub fn new(f: File) -> Arc<Self> {
        Arc::new(Self(Mutex::new(f)))
    }
    pub fn read(&self, at: u64, n: usize) -> std::io::Result<Vec<u8>> {
        let mut f = self.0.lock().map_err(|_| std::io::ErrorKind::Other)?;
        f.seek(SeekFrom::Start(at))?;
        let mut v = vec![0; n];
        f.read_exact(&mut v)?;
        Ok(v)
    }
}
enum Place {
    Ram(Vec<u8>),
    Disk(Arc<Segment>, u64, usize),
}
/// Eine gepackte Kachel.
pub(crate) struct Chunk {
    pub hash: u128,
    /// Länge ausgepackt
    pub len: usize,
    place: Place,
}
impl Drop for Chunk {
    fn drop(&mut self) {
        if let Place::Ram(v) = &self.place {
            RAM.fetch_sub(v.len(), Relaxed);
        }
    }
}
impl Chunk {
    pub fn on_disk(hash: u128, len: usize, file: Arc<Segment>, at: u64, n: usize) -> Arc<Self> {
        Arc::new(Self { hash, len, place: Place::Disk(file, at, n) })
    }
    /// Länge gepackt.
    pub fn size(&self) -> usize {
        match &self.place {
            Place::Ram(v) => v.len(),
            Place::Disk(_, _, n) => *n,
        }
    }
    pub fn packed(&self) -> std::io::Result<Vec<u8>> {
        match &self.place {
            Place::Ram(v) => Ok(v.clone()),
            Place::Disk(f, at, n) => f.read(*at, *n),
        }
    }
    fn open(&self) -> Option<Vec<u8>> {
        let p = self.packed().ok()?;
        let mut v = Vec::with_capacity(self.len);
        ZlibDecoder::new(&p[..]).take(self.len as u64 + 1).read_to_end(&mut v).ok()?;
        (v.len() == self.len && xxh3_128(&v) == self.hash).then_some(v)
    }
}

/// Alle Kacheln, die es gerade gibt, und die angefangene Datei.
#[derive(Default)]
struct Depot {
    known: HashMap<u128, Weak<Chunk>>,
    clean_at: usize,
    file: Option<(Arc<Segment>, u64)>,
}
static DEPOT: LazyLock<Mutex<Depot>> = LazyLock::new(Mutex::default);

fn find(hash: u128, len: usize) -> Option<Arc<Chunk>> {
    DEPOT.lock().ok()?.known.get(&hash)?.upgrade().filter(|c| c.len == len)
}
/// Legt eine Kachel ab, die es noch nicht gibt.
fn keep(hash: u128, raw: &[u8]) -> Arc<Chunk> {
    let mut e = ZlibEncoder::new(Vec::with_capacity(raw.len() / 2), Compression::fast());
    // In einen Vektor zu schreiben schlägt nicht fehl.
    let _ = e.write_all(raw);
    let v = e.finish().unwrap_or_default();
    let place = if RAM.load(Relaxed) + v.len() > KEEP { spill(&v) } else { None };
    let place = place.unwrap_or_else(|| {
        RAM.fetch_add(v.len(), Relaxed);
        Place::Ram(v)
    });
    let c = Arc::new(Chunk { hash, len: raw.len(), place });
    if let Ok(mut d) = DEPOT.lock() {
        if d.known.len() >= d.clean_at {
            d.known.retain(|_, w| w.strong_count() > 0);
            d.clean_at = (d.known.len() * 2).max(4096);
        }
        d.known.insert(hash, Arc::downgrade(&c));
    }
    c
}
fn spill(v: &[u8]) -> Option<Place> {
    let (seg, at) = {
        let mut d = DEPOT.lock().ok()?;
        if d.file.as_ref().is_none_or(|f| f.1 >= SEGMENT) {
            d.file = Some((Segment::new(pixelflop_sys::swap::nameless(&swap::dir()).ok()?), 0));
        }
        let (f, at) = d.file.as_mut()?;
        let o = (f.clone(), *at);
        *at += v.len() as u64;
        o
    };
    {
        let mut f = seg.0.lock().ok()?;
        f.seek(SeekFrom::Start(at)).ok()?;
        f.write_all(v).ok()?;
    }
    Some(Place::Disk(seg, at, v.len()))
}

/// Maße und Kanäle eines Bilds, ohne die Pixel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Form {
    w: u32,
    h: u32,
    /// 1 für Masken, 4 für Bilder
    ch: u8,
    #[serde(default)]
    deep: bool,
    #[serde(default)]
    float: bool,
    #[serde(default)]
    lab: bool,
    #[serde(default)]
    k: Option<Box<Form>>,
}
impl Form {
    pub fn is_mask(&self) -> bool {
        self.ch == 1
    }
    /// Zulässige Größe? Schützt vor beschädigten Dateien.
    pub fn ok(&self) -> bool {
        matches!(self.ch, 1 | 4) && (self.w == 0 || self.h == 0 || crate::document::size_ok(self.w, self.h)) && self.k.as_ref().is_none_or(|k| k.k.is_none() && k.ok())
    }
}
/// Was sich in Kacheln zerlegen lässt.
pub(crate) trait Body: Default + Send + Sync + 'static {
    fn form(&self) -> Form;
    fn blank(f: &Form) -> Option<Self>;
    /// Flächen mit Bytes je Pixel.
    fn planes(&self) -> Vec<(&[u8], usize)>;
    fn planes_mut(&mut self) -> Vec<(&mut [u8], usize)>;
    fn width(&self) -> usize;
}
impl Body for Mask {
    fn form(&self) -> Form {
        Form { w: self.w, h: self.h, ch: 1, deep: false, float: false, lab: false, k: None }
    }
    fn blank(f: &Form) -> Option<Self> {
        (f.ch == 1).then(|| Mask::new(f.w, f.h, 0))
    }
    fn planes(&self) -> Vec<(&[u8], usize)> {
        vec![(&self.data, 1)]
    }
    fn planes_mut(&mut self) -> Vec<(&mut [u8], usize)> {
        vec![(&mut self.data, 1)]
    }
    fn width(&self) -> usize {
        self.w as usize
    }
}
impl Body for PixelBuf {
    fn form(&self) -> Form {
        Form { w: self.w, h: self.h, ch: 4, deep: self.lo.is_some(), float: self.fl.is_some(), lab: self.lab, k: self.k.as_ref().map(|k| Box::new(k.form())) }
    }
    fn blank(f: &Form) -> Option<Self> {
        if f.ch != 4 {
            return None;
        }
        let mut p = PixelBuf::new(f.w, f.h);
        p.lo = f.deep.then(|| swap::Buf::zeroed(p.data.len()));
        p.fl = f.float.then(|| swap::Buf::zeroed(p.data.len()));
        p.lab = f.lab;
        if let Some(k) = &f.k {
            p.k = Some(Box::new(Self::blank(k)?));
        }
        Some(p)
    }
    fn planes(&self) -> Vec<(&[u8], usize)> {
        let mut v: Vec<(&[u8], usize)> = vec![(&self.data, 4)];
        v.extend(self.lo.as_ref().map(|l| (&l[..], 4)));
        v.extend(self.fl.as_ref().map(|f| (bytemuck::cast_slice::<f32, u8>(f), 16)));
        v.extend(self.k.iter().flat_map(|k| k.planes()));
        v
    }
    fn planes_mut(&mut self) -> Vec<(&mut [u8], usize)> {
        let mut v: Vec<(&mut [u8], usize)> = vec![(&mut self.data, 4)];
        v.extend(self.lo.as_mut().map(|l| (&mut l[..], 4)));
        v.extend(self.fl.as_mut().map(|f| (bytemuck::cast_slice_mut::<f32, u8>(f), 16)));
        v.extend(self.k.iter_mut().flat_map(|k| k.planes_mut()));
        v
    }
    fn width(&self) -> usize {
        self.w as usize
    }
}

/// Zeilen einer Kachel hintereinander.
fn gather(p: &[u8], line: usize, rows: std::ops::Range<usize>, from: usize, n: usize, out: &mut Vec<u8>) {
    out.clear();
    for y in rows {
        out.extend_from_slice(&p[y * line + from..][..n]);
    }
}

/// Ein Bild aus gepackten Kacheln.
#[derive(Clone)]
pub(crate) struct Pack {
    pub form: Form,
    pub parts: Vec<Arc<Chunk>>,
    /// Bytes, die eigens für dieses Bild dazukamen.
    pub fresh: usize,
}
impl Pack {
    pub fn new<T: Body>(b: &T) -> Self {
        let w = b.width();
        let (mut parts, mut fresh) = (vec![], 0);
        for (p, n) in b.planes().into_iter().filter(|p| !p.0.is_empty()) {
            let line = w * n;
            let list: Vec<(Arc<Chunk>, usize)> = (0..(p.len() / line).div_ceil(SIDE) * w.div_ceil(SIDE))
                .into_par_iter()
                .map_init(Vec::new, |buf, i| {
                    let (x, y) = (i % w.div_ceil(SIDE) * SIDE, i / w.div_ceil(SIDE) * SIDE);
                    gather(p, line, y..(y + SIDE).min(p.len() / line), x * n, (w - x).min(SIDE) * n, buf);
                    let hash = xxh3_128(buf);
                    find(hash, buf.len()).map(|c| (c, 0)).unwrap_or_else(|| {
                        let c = keep(hash, buf);
                        let n = c.size();
                        (c, n)
                    })
                })
                .collect();
            for (c, n) in list {
                parts.push(c);
                fresh += n;
            }
        }
        Self { form: b.form(), parts, fresh }
    }
    /// Packt aus. Kacheln, die in `like` genauso stehen, werden von dort kopiert.
    pub fn open<T: Body>(&self, like: Option<&T>) -> T {
        let Some(mut o) = T::blank(&self.form) else { return T::default() };
        let w = o.width();
        let like = like.filter(|l| l.form() == self.form).map(T::planes);
        let mut at = 0;
        for (k, (p, n)) in o.planes_mut().into_iter().enumerate().filter(|p| !p.1.0.is_empty()) {
            let line = w * n;
            let cols = w.div_ceil(SIDE);
            let count = (p.len() / line).div_ceil(SIDE) * cols;
            let Some(parts) = self.parts.get(at..at + count) else {
                BROKEN.store(true, Relaxed);
                break;
            };
            at += count;
            let old = like.as_ref().map(|l| l[k].0);
            p.par_chunks_mut(line * SIDE).zip(parts.par_chunks(cols)).enumerate().for_each_init(Vec::new, |buf, (band, (rows, parts))| {
                for (i, c) in parts.iter().enumerate() {
                    let (x, len) = (i * SIDE * n, (w - i * SIDE).min(SIDE) * n);
                    let h = rows.len() / line;
                    if let Some(o) = old {
                        gather(o, line, band * SIDE..band * SIDE + h, x, len, buf);
                    }
                    if old.is_none() || xxh3_128(buf) != c.hash {
                        match c.open().filter(|v| v.len() == h * len) {
                            Some(v) => *buf = v,
                            None => {
                                BROKEN.store(true, Relaxed);
                                continue;
                            }
                        }
                    }
                    rows.chunks_exact_mut(line).zip(buf.chunks_exact(len)).for_each(|(r, s)| r[x..x + len].copy_from_slice(s));
                }
            });
        }
        o
    }
}

/// Ein Bild, das je nach Bedarf offen oder gepackt vorliegt.
pub(crate) struct Cell<T: Body>(Mutex<Live<T>>);
struct Live<T> {
    raw: Option<Arc<T>>,
    /// Zuletzt ausgegebene Fassung; solange sie jemand benutzt, wird nicht neu ausgepackt.
    seen: Weak<T>,
    pack: Option<Pack>,
    waiting: bool,
}
impl<T: Body> Cell<T> {
    pub fn new(b: &Arc<T>) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Live { raw: Some(b.clone()), seen: Arc::downgrade(b), pack: None, waiting: false })))
    }
    pub fn from_pack(p: Pack) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Live { raw: None, seen: Weak::new(), pack: Some(p), waiting: false })))
    }
    fn live(&self) -> std::sync::MutexGuard<'_, Live<T>> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    pub fn holds(&self, b: &Arc<T>) -> bool {
        self.live().seen.upgrade().is_some_and(|s| Arc::ptr_eq(&s, b))
    }
    /// Adresse der offenen Fassung, solange es eine gibt.
    pub fn address(&self) -> Option<usize> {
        self.live().seen.upgrade().map(|b| Arc::as_ptr(&b) as usize)
    }
    pub fn open(&self, like: Option<&T>) -> Arc<T> {
        let mut l = self.live();
        if let Some(b) = l.raw.clone().or_else(|| l.seen.upgrade()) {
            return b;
        }
        let b = Arc::new(l.pack.as_ref().map(|p| p.open(like)).unwrap_or_default());
        l.seen = Arc::downgrade(&b);
        b
    }
    /// Gepackte Fassung; entsteht beim ersten Mal.
    pub fn pack(&self) -> Pack {
        let raw = {
            let l = self.live();
            match (&l.pack, &l.raw) {
                (Some(p), _) => return p.clone(),
                (None, r) => r.clone().unwrap_or_default(),
            }
        };
        // Ohne Sperre, damit die Oberfläche währenddessen weiter lesen kann.
        let p = Pack::new(&*raw);
        self.live().pack.get_or_insert(p).clone()
    }
    /// Gibt die offene Fassung frei.
    pub fn close(&self) {
        self.pack();
        let mut l = self.live();
        (l.raw, l.waiting) = (None, false);
    }
    /// Größe der offenen Fassung, wenn sie noch nicht zum Packen vorgemerkt ist.
    pub fn open_bytes(&self) -> usize {
        let l = self.live();
        l.raw.as_ref().filter(|_| !l.waiting).map_or(0, |b| b.planes().iter().map(|p| p.0.len()).sum())
    }
    pub fn packed_bytes(&self) -> usize {
        self.live().pack.as_ref().map_or(0, |p| p.fresh)
    }
    /// Packt im Hintergrund.
    pub fn later(self: &Arc<Self>) {
        self.live().waiting = true;
        let me = self.clone();
        send(Box::new(move || me.close()));
    }
}

type Job = Box<dyn FnOnce() + Send>;
/// Ein einzelner Faden packt der Reihe nach; das Zerlegen selbst nutzt alle Kerne.
static WORKER: LazyLock<Option<Mutex<std::sync::mpsc::Sender<Job>>>> = LazyLock::new(|| {
    let (tx, rx) = std::sync::mpsc::channel::<Job>();
    std::thread::Builder::new().name("Protokoll".into()).spawn(move || rx.into_iter().for_each(|j| j())).ok()?;
    Some(Mutex::new(tx))
});
fn send(j: Job) {
    let left = match WORKER.as_ref().and_then(|w| w.lock().ok()) {
        Some(w) => w.send(j).err().map(|e| e.0),
        None => Some(j),
    };
    if let Some(j) = left {
        j();
    }
}
/// Wartet, bis alles Vorgemerkte gepackt ist.
pub fn wait() {
    let (tx, rx) = std::sync::mpsc::channel();
    send(Box::new(move || _ = tx.send(())));
    let _ = rx.recv();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packs_every_kind_of_image() {
        for (depth, cmyk) in [(8, false), (16, true), (32, false)] {
            let mut p = PixelBuf::new(700, 300);
            p.set_depth(depth);
            p.rows(|y, r| (0..r.len()).for_each(|x| r.put(x, [(x % 251) as f32 + 0.3, y as f32 / 2.0, 9.7, 255.0])));
            if cmyk {
                p.k = Some(Box::new(p.clone()));
            }
            let a = Pack::new(&p);
            assert!(a.open::<PixelBuf>(None) == p);
            let mut q = p.clone();
            q.put(600, 299, [1.0, 2.0, 3.0, 4.0]);
            // Nur die veränderte Kachel kommt dazu, je Fläche eine.
            let b = Pack::new(&q);
            let new = b.parts.iter().filter(|c| !a.parts.iter().any(|d| d.hash == c.hash)).count();
            assert_eq!(new, if depth == 8 { 1 } else if depth == 16 { 2 } else { 3 });
            assert!(b.open(Some(&p)) == q && a.open(Some(&q)) == p);
        }
        let mut m = Mask::new(300, 20, 0);
        m.set(299, 19, 200);
        assert!(Pack::new(&m).open::<Mask>(None) == m);
        assert!(Pack::new(&PixelBuf::default()).open::<PixelBuf>(None) == PixelBuf::default());
    }
}
