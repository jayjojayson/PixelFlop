//! Protokoll. Jeder Schritt ist ein vollständiges Dokument, dessen Pixel sich die Schritte teilen.
//!
//! Offen liegt nur der aktuelle Schritt. Die übrigen halten ihre Pixel in Zellen, die bei großen Bildern im
//! Hintergrund gepackt werden (siehe `pack`). Beim Sichern lässt sich das Protokoll neben dem Bild aufheben.

use crate::buffer::{Mask, PixelBuf};
use crate::color::Profile;
use crate::document::{Document, Layer, LayerId, new_id};
use crate::io::project::{self, Slot, visit_doc};
use crate::io::{Error, Result};
use crate::pack::{Body, Cell, Chunk, Form, Pack, Segment};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Weak};

/// So viel darf neben dem aktuellen Schritt offen bleiben, damit Rückgängig sofort wirkt.
const OPEN: usize = 256 << 20;

/// Pixel eines Schritts in der Reihenfolge von `visit_doc`.
#[derive(Clone)]
enum Held {
    Pixels(Arc<Cell<PixelBuf>>),
    Mask(Arc<Cell<Mask>>),
    /// Eingebettete Dokumente bleiben, wie sie sind.
    Doc,
}
pub struct Entry {
    pub name: String,
    /// Unveränderliche Kennung, um den gespeicherten Stand wiederzufinden.
    pub id: u64,
    /// Beim aktuellen Schritt vollständig, sonst ohne Pixel.
    doc: Document,
    /// Beim aktuellen Schritt nur, woraus er geöffnet wurde.
    held: Vec<Held>,
}

#[derive(Default)]
struct Known {
    pixels: HashMap<usize, Weak<Cell<PixelBuf>>>,
    masks: HashMap<usize, Weak<Cell<Mask>>>,
}
fn cell_of<T: Body>(known: &mut HashMap<usize, Weak<Cell<T>>>, b: &Arc<T>) -> Arc<Cell<T>> {
    let k = Arc::as_ptr(b) as usize;
    if let Some(c) = known.get(&k).and_then(Weak::upgrade).filter(|c| c.holds(b)) {
        return c;
    }
    let c = Cell::new(b);
    known.insert(k, Arc::downgrade(&c));
    c
}
impl Known {
    /// Nimmt die Pixel aus einem Dokument heraus.
    fn stow(&mut self, d: &mut Document) -> Vec<Held> {
        let mut held = vec![];
        let sel = d.selection.is_some();
        let _ = visit_doc(d, sel, &mut |s| {
            held.push(match s {
                Slot::Pixels(p) => Held::Pixels(cell_of(&mut self.pixels, &std::mem::take(p))),
                Slot::Mask(m) => Held::Mask(cell_of(&mut self.masks, &std::mem::take(m))),
                Slot::Doc(_) => Held::Doc,
            });
            Ok(())
        });
        held
    }
}
/// Setzt die Pixel wieder ein. `like` liefert Vergleichsbilder an denselben Stellen.
fn fill(d: &mut Document, held: &[Held], like: &[Held]) {
    let sel = d.selection.is_some();
    let mut i = 0;
    let _ = visit_doc(d, sel, &mut |s| {
        match (s, held.get(i), like.get(i)) {
            (Slot::Pixels(p), Some(Held::Pixels(c)), Some(Held::Pixels(o))) if !Arc::ptr_eq(c, o) => *p = c.open(Some(&*o.open(None))),
            (Slot::Pixels(p), Some(Held::Pixels(c)), _) => *p = c.open(None),
            (Slot::Mask(m), Some(Held::Mask(c)), _) => *m = c.open(None),
            _ => {}
        }
        i += 1;
        Ok(())
    });
}

pub struct History {
    pub entries: Vec<Entry>,
    pub pos: usize,
    pub max_steps: usize,
    /// Grenze für gepackte Schritte, im Arbeitsspeicher und auf der Festplatte.
    pub max_bytes: usize,
    next: u64,
    known: Known,
}

impl History {
    pub fn new(name: &str, doc: Document) -> Self {
        Self { entries: vec![Entry { name: name.into(), doc, id: 0, held: vec![] }], pos: 0, max_steps: 100, max_bytes: 16 << 30, next: 1, known: Known::default() }
    }
    fn close(&mut self) {
        let e = &mut self.entries[self.pos];
        // Zellen, aus denen dieser Schritt geöffnet wurde, gelten weiter.
        for h in &e.held {
            match h {
                Held::Pixels(c) => _ = c.address().map(|k| self.known.pixels.insert(k, Arc::downgrade(c))),
                Held::Mask(c) => _ = c.address().map(|k| self.known.masks.insert(k, Arc::downgrade(c))),
                Held::Doc => {}
            }
        }
        e.held = self.known.stow(&mut e.doc);
    }
    pub fn push(&mut self, name: &str, doc: &Document) {
        self.entries.truncate(self.pos + 1);
        self.close();
        self.entries.push(Entry { name: name.into(), doc: doc.clone(), id: self.next, held: vec![] });
        self.next += 1;
        self.pos = self.entries.len() - 1;
        self.tidy();
        while self.entries.len() > 2 && (self.entries.len() > self.max_steps || self.bytes() > self.max_bytes) {
            self.entries.remove(0);
            self.pos -= 1;
        }
    }
    /// Ersetzt den letzten Schritt, wenn er denselben Namen trägt (etwa beim Ziehen eines Reglers).
    pub fn push_merged(&mut self, name: &str, doc: &Document) {
        if self.pos > 0 && self.pos + 1 == self.entries.len() && self.entries[self.pos].name == name {
            self.entries[self.pos] = Entry { name: name.into(), doc: doc.clone(), id: self.next, held: vec![] };
            self.next += 1;
        } else {
            self.push(name, doc);
        }
    }
    pub fn current(&self) -> &Entry {
        &self.entries[self.pos]
    }
    /// Dokument des aktuellen Schritts.
    pub fn now(&self) -> &Document {
        &self.entries[self.pos].doc
    }
    pub fn now_mut(&mut self) -> &mut Document {
        &mut self.entries[self.pos].doc
    }
    /// Dokument eines beliebigen Schritts.
    pub fn doc(&self, i: usize) -> Option<Document> {
        let e = self.entries.get(i)?;
        let mut d = e.doc.clone();
        if i != self.pos {
            fill(&mut d, &e.held, &[]);
        }
        Some(d)
    }
    /// Jüngste Auswahl dieser Größe bis zum aktuellen Schritt.
    pub fn last_selection(&self, w: u32, h: u32) -> Option<Arc<Mask>> {
        self.entries[..=self.pos].iter().enumerate().rev().filter(|(_, e)| e.doc.selection.is_some()).find_map(|(i, e)| {
            // Die Auswahl kommt in der Reihenfolge immer zuletzt.
            let m = match e.held.last() {
                Some(Held::Mask(c)) if i != self.pos => c.open(None),
                _ => e.doc.selection.clone()?,
            };
            (m.w == w && m.h == h).then_some(m)
        })
    }
    pub fn goto(&mut self, i: usize) -> Document {
        let i = i.min(self.entries.len() - 1);
        if i != self.pos {
            self.close();
            let held = self.entries[i].held.clone();
            let like = self.entries[self.pos].held.clone();
            fill(&mut self.entries[i].doc, &held, &like);
            self.pos = i;
            self.tidy();
        }
        self.now().clone()
    }
    pub fn can_undo(&self) -> bool {
        self.pos > 0
    }
    pub fn can_redo(&self) -> bool {
        self.pos + 1 < self.entries.len()
    }
    /// Packt, was weit vom aktuellen Schritt liegt und nirgends mehr gebraucht wird.
    fn tidy(&mut self) {
        let mut seen = HashSet::new();
        let mut now = self.now().clone();
        for h in self.known.stow(&mut now) {
            seen.insert(address(&h));
        }
        let mut order: Vec<usize> = (0..self.entries.len()).filter(|i| *i != self.pos).collect();
        order.sort_by_key(|i| i.abs_diff(self.pos));
        let mut open = 0;
        for h in order.into_iter().flat_map(|i| &self.entries[i].held) {
            if !seen.insert(address(h)) {
                continue;
            }
            let n = match h {
                Held::Pixels(c) => c.open_bytes(),
                Held::Mask(c) => c.open_bytes(),
                Held::Doc => 0,
            };
            open += n;
            if n > 0 && open > OPEN {
                match h {
                    Held::Pixels(c) => c.later(),
                    Held::Mask(c) => c.later(),
                    Held::Doc => {}
                }
            }
        }
        self.known.pixels.retain(|_, c| c.strong_count() > 0);
        self.known.masks.retain(|_, c| c.strong_count() > 0);
    }
    /// Platz aller Schritte außer dem aktuellen; gemeinsam genutzte Pixel zählen einmal.
    pub fn bytes(&self) -> usize {
        let mut seen = HashSet::new();
        self.entries
            .iter()
            .flat_map(|e| &e.held)
            .filter(|h| seen.insert(address(h)))
            .map(|h| match h {
                Held::Pixels(c) => c.open_bytes() + c.packed_bytes(),
                Held::Mask(c) => c.open_bytes() + c.packed_bytes(),
                Held::Doc => 0,
            })
            .sum()
    }
    /// Alles bis zum aktuellen Schritt, um es im Hintergrund aufzuheben.
    pub fn archive(&mut self) -> Archive {
        let mut steps = vec![];
        for (i, e) in self.entries[..=self.pos].iter().enumerate() {
            let mut doc = e.doc.clone();
            let held = if i == self.pos { self.known.stow(&mut doc) } else { e.held.clone() };
            steps.push(Step { name: e.name.clone(), doc, held });
        }
        Archive { steps }
    }
    /// Setzt ein aufgehobenes Protokoll vor das frisch geladene Dokument.
    pub fn restore(a: Archive, doc: Document) -> Self {
        let mut h = Self::new("", doc);
        let mut steps = a.steps;
        let Some(last) = steps.pop() else { return h };
        // Ebenen haben beim Laden neue Kennungen bekommen; frühere Schritte ziehen nach.
        let ids = |d: &Document| d.all_layers().iter().map(|l| l.id).collect::<Vec<_>>();
        let mut map: HashMap<LayerId, LayerId> = ids(&last.doc).into_iter().zip(ids(h.now())).collect();
        h.entries[0].name = last.name;
        h.entries[0].id = steps.len() as u64;
        let mut all: Vec<Entry> = steps
            .into_iter()
            .enumerate()
            .map(|(i, mut s)| {
                rename(&mut s.doc, &mut map);
                Entry { name: s.name, id: i as u64, doc: s.doc, held: s.held }
            })
            .collect();
        all.append(&mut h.entries);
        h.entries = all;
        h.pos = h.entries.len() - 1;
        h.next = h.entries.len() as u64;
        h
    }
}
fn address(h: &Held) -> usize {
    match h {
        Held::Pixels(c) => Arc::as_ptr(c) as usize,
        Held::Mask(c) => Arc::as_ptr(c) as usize,
        Held::Doc => 0,
    }
}
fn rename(d: &mut Document, map: &mut HashMap<LayerId, LayerId>) {
    let mut to = |id: LayerId| *map.entry(id).or_insert_with(new_id);
    for l in &mut d.layers {
        l.walk_mut(&mut |l: &mut Layer| l.id = to(l.id));
    }
    d.active = to(d.active);
    d.selected.iter_mut().for_each(|i| *i = to(*i));
    d.comps.iter_mut().flat_map(|c| &mut c.states).for_each(|s| s.id = to(s.id));
}

struct Step {
    name: String,
    doc: Document,
    held: Vec<Held>,
}
/// Ein Protokoll zum Aufheben. Schreiben und Lesen dürfen in einem anderen Faden laufen.
pub struct Archive {
    steps: Vec<Step>,
}

const MAGIC: &[u8] = b"PIXELFLOP-VERLAUF1";
#[derive(Serialize, Deserialize)]
struct Index {
    /// Prüfsumme der Bilddatei, zu der das Protokoll gehört.
    file: String,
    steps: Vec<StepIndex>,
    images: Vec<(Form, Vec<u32>)>,
    /// Prüfsumme, Länge ausgepackt, Stelle, Länge gepackt.
    chunks: Vec<(String, u32, u64, u32)>,
    /// Farbprofile und eingebettete Projektdateien: Stelle und Länge.
    blobs: Vec<(u64, u64)>,
}
#[derive(Serialize, Deserialize)]
struct StepIndex {
    name: String,
    doc: Document,
    selection: bool,
    profile: Option<usize>,
    slots: Vec<SlotIndex>,
}
#[derive(Serialize, Deserialize, Clone, Copy)]
enum SlotIndex {
    P(usize),
    M(usize),
    D(usize),
}

/// Prüfsumme einer Bilddatei.
pub fn fingerprint(data: &[u8]) -> String {
    format!("{:032x}", xxhash_rust::xxh3::xxh3_128(data))
}

impl Archive {
    pub fn len(&self) -> usize {
        self.steps.len()
    }
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
    /// Schreibt das Protokoll. Passt es nicht in `limit` Bytes, fallen die ältesten Schritte weg.
    pub fn write(mut self, path: &Path, file: &str, limit: u64) -> Result<()> {
        // Von hinten zählen, wie viele Schritte hineinpassen.
        let (mut seen, mut total, mut first) = (HashSet::new(), 0u64, self.steps.len());
        for (i, s) in self.steps.iter().enumerate().rev() {
            for h in &s.held {
                if let Some(p) = pack(h) {
                    total += p.parts.iter().filter(|c| seen.insert(c.hash)).map(|c| c.size() as u64).sum::<u64>();
                }
            }
            if total > limit {
                break;
            }
            first = i;
        }
        self.steps.drain(..first.min(self.steps.len().saturating_sub(1)));
        let tmp = path.with_extension("neu");
        let r = self.put(&tmp, file).and_then(|()| Ok(std::fs::rename(&tmp, path)?));
        if r.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        r
    }
    fn put(&self, path: &Path, file: &str) -> Result<()> {
        let mut f = std::io::BufWriter::new(File::create(path)?);
        f.write_all(MAGIC)?;
        let mut at = MAGIC.len() as u64;
        let mut ix = Index { file: file.into(), steps: vec![], images: vec![], chunks: vec![], blobs: vec![] };
        let (mut images, mut chunks, mut blobs) = (HashMap::new(), HashMap::new(), HashMap::new());
        let mut blob = |f: &mut dyn Write, ix: &mut Index, at: &mut u64, key: usize, data: &[u8]| -> Result<usize> {
            if let Some(i) = blobs.get(&key) {
                return Ok(*i);
            }
            f.write_all(data)?;
            ix.blobs.push((*at, data.len() as u64));
            *at += data.len() as u64;
            blobs.insert(key, ix.blobs.len() - 1);
            Ok(ix.blobs.len() - 1)
        };
        for (n, s) in self.steps.iter().enumerate() {
            let mut slots = vec![];
            // Den letzten Schritt liefert die Bilddatei selbst.
            let last = n + 1 == self.steps.len();
            let mut inner = vec![];
            let mut doc = s.doc.clone();
            let sel = doc.selection.is_some();
            if !last {
                visit_doc(&mut doc, sel, &mut |s| {
                    if let Slot::Doc(d) = s {
                        inner.push(d.clone());
                    }
                    Ok(())
                })?;
            }
            let mut inner = inner.into_iter();
            for h in s.held.iter().filter(|_| !last) {
                let Some(p) = pack(h) else {
                    let d = inner.next().ok_or(Error::Damaged("Daten"))?;
                    let key = Arc::as_ptr(&d) as usize;
                    slots.push(SlotIndex::D(blob(&mut f, &mut ix, &mut at, key, &project::encode(&d)?)?));
                    continue;
                };
                let i = match images.get(&address(h)) {
                    Some(i) => *i,
                    None => {
                        let mut parts = Vec::with_capacity(p.parts.len());
                        for c in &p.parts {
                            let i = match chunks.get(&c.hash) {
                                Some(i) => *i,
                                None => {
                                    let d = c.packed()?;
                                    f.write_all(&d)?;
                                    ix.chunks.push((format!("{:032x}", c.hash), c.len as u32, at, d.len() as u32));
                                    at += d.len() as u64;
                                    chunks.insert(c.hash, ix.chunks.len() as u32 - 1);
                                    ix.chunks.len() as u32 - 1
                                }
                            };
                            parts.push(i);
                        }
                        ix.images.push((p.form.clone(), parts));
                        images.insert(address(h), ix.images.len() - 1);
                        ix.images.len() - 1
                    }
                };
                slots.push(if matches!(h, Held::Mask(_)) { SlotIndex::M(i) } else { SlotIndex::P(i) });
            }
            let profile = match &s.doc.color.profile {
                Some(p) if !last => Some(blob(&mut f, &mut ix, &mut at, Arc::as_ptr(p) as usize, &p.icc)?),
                _ => None,
            };
            ix.steps.push(StepIndex { name: s.name.clone(), doc: s.doc.clone(), selection: sel, profile, slots });
        }
        let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
        serde_json::to_writer(&mut z, &ix).map_err(|_| Error::Damaged("JSON"))?;
        f.write_all(&z.finish()?)?;
        f.write_all(&at.to_le_bytes())?;
        f.flush()?;
        Ok(())
    }
    /// Liest ein Protokoll, wenn es zu genau dieser Bilddatei gehört. Kacheln kommen erst bei Bedarf von der Festplatte.
    pub fn read(path: &Path, file: &str) -> Result<Self> {
        let bad = || Error::Damaged("Daten");
        let mut f = File::open(path)?;
        let size = f.metadata()?.len();
        let mut head = vec![0; MAGIC.len()];
        f.read_exact(&mut head)?;
        if head != MAGIC || size < MAGIC.len() as u64 + 8 {
            return Err(bad());
        }
        f.seek(SeekFrom::End(-8))?;
        let mut b = [0; 8];
        f.read_exact(&mut b)?;
        let at = u64::from_le_bytes(b);
        if at < MAGIC.len() as u64 || at > size - 8 {
            return Err(bad());
        }
        f.seek(SeekFrom::Start(at))?;
        let mut z = vec![0; (size - 8 - at) as usize];
        f.read_exact(&mut z)?;
        // Schutz vor aufgeblähten Dateien.
        let ix: Index = serde_json::from_reader(ZlibDecoder::new(&z[..]).take(2 << 30)).map_err(|_| Error::Damaged("JSON"))?;
        if ix.file != file {
            return Err(Error::Damaged("Verlauf"));
        }
        let seg = Segment::new(f);
        let chunks: Vec<Arc<Chunk>> = ix
            .chunks
            .iter()
            .map(|(h, len, p, n)| {
                let ok = *len as usize <= 256 * 256 * 16 && p.checked_add(*n as u64).is_some_and(|e| e <= at);
                let hash = u128::from_str_radix(h, 16).ok().filter(|_| ok).ok_or_else(bad)?;
                Ok(Chunk::on_disk(hash, *len as usize, seg.clone(), *p, *n as usize))
            })
            .collect::<Result<_>>()?;
        let mut cells = vec![];
        for (form, parts) in ix.images {
            if !form.ok() {
                return Err(Error::TooLarge);
            }
            let parts: Vec<Arc<Chunk>> = parts.iter().map(|i| chunks.get(*i as usize).cloned().ok_or_else(bad)).collect::<Result<_>>()?;
            let mask = form.is_mask();
            let p = Pack { form, parts, fresh: 0 };
            cells.push(if mask { Held::Mask(Cell::from_pack(p)) } else { Held::Pixels(Cell::from_pack(p)) });
        }
        let blob = |i: usize| -> Result<Vec<u8>> {
            let (p, n) = *ix.blobs.get(i).ok_or_else(bad)?;
            p.checked_add(n).filter(|e| *e <= at).ok_or_else(bad)?;
            Ok(seg.read(p, n as usize)?)
        };
        let mut docs: HashMap<usize, Arc<Document>> = HashMap::new();
        let mut profiles: HashMap<usize, Arc<Profile>> = HashMap::new();
        let mut steps = vec![];
        let count = ix.steps.len();
        for (n, s) in ix.steps.into_iter().enumerate() {
            let mut doc = s.doc;
            let mut held = vec![];
            for x in &s.slots {
                held.push(match *x {
                    SlotIndex::P(i) => cells.get(i).filter(|c| matches!(c, Held::Pixels(_))).cloned().ok_or_else(bad)?,
                    SlotIndex::M(i) => cells.get(i).filter(|c| matches!(c, Held::Mask(_))).cloned().ok_or_else(bad)?,
                    SlotIndex::D(i) => {
                        if let std::collections::hash_map::Entry::Vacant(e) = docs.entry(i) {
                            e.insert(Arc::new(project::decode(&blob(i)?)?));
                        }
                        Held::Doc
                    }
                });
            }
            if let Some(i) = s.profile {
                if let std::collections::hash_map::Entry::Vacant(e) = profiles.entry(i) {
                    e.insert(Profile::parse(&blob(i)?).ok_or(Error::Damaged("Farbprofil"))?);
                }
                doc.color.profile = profiles.get(&i).cloned();
            }
            doc.color.hdr = doc.depth == 32;
            if n + 1 < count {
                let mut i = 0;
                visit_doc(&mut doc, s.selection, &mut |x| {
                    match (x, s.slots.get(i)) {
                        (Slot::Doc(d), Some(SlotIndex::D(k))) => *d = docs.get(k).cloned().ok_or_else(bad)?,
                        (Slot::Pixels(_), Some(SlotIndex::P(_))) | (Slot::Mask(_), Some(SlotIndex::M(_))) => {}
                        _ => return Err(bad()),
                    }
                    i += 1;
                    Ok(())
                })?;
                doc.layers.iter_mut().for_each(|l| l.walk_mut(&mut |l| if let Some(v) = &mut l.vector { v.refresh() }));
            }
            steps.push(Step { name: s.name, doc, held });
        }
        Ok(Self { steps })
    }
}
fn pack(h: &Held) -> Option<Pack> {
    match h {
        Held::Pixels(c) => Some(c.pack()),
        Held::Mask(c) => Some(c.pack()),
        Held::Doc => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Document {
        let mut d = Document::new(900, 700, 72.0, Some([255; 4]), "Hintergrund");
        let mut l = Layer::raster("Oben", PixelBuf::filled(300, 300, [9, 8, 7, 255]), 10, 20);
        l.mask = Some(crate::document::LayerMask::new(Mask::new(900, 700, 200)));
        d.layers.push(l);
        d
    }
    fn paint(d: &mut Document, i: usize, v: u8) {
        Arc::make_mut(&mut d.layers[i].pixels).set(5, 5, [v; 4]);
    }

    #[test]
    fn steps_come_back_even_when_packed() {
        let mut d = sample();
        let mut h = History::new("Neu", d.clone());
        for i in 1..6u8 {
            paint(&mut d, (i % 2) as usize, i);
            if i == 3 {
                d.selection = Some(Arc::new(Mask::new(900, 700, 77)));
            }
            h.push(&format!("Schritt {i}"), &d);
        }
        // Alles packen, als wäre das Bild riesig.
        for c in h.entries.iter().flat_map(|e| &e.held) {
            match c {
                Held::Pixels(c) => c.close(),
                Held::Mask(c) => c.close(),
                Held::Doc => {}
            }
        }
        assert_eq!(h.last_selection(900, 700).unwrap().data[0], 77);
        let old = h.doc(2).unwrap();
        assert!(old.layers[0].pixels.get(5, 5) == [2; 4] && old.layers[1].pixels.get(5, 5) == [1; 4] && old.selection.is_none());
        let first = h.goto(0);
        assert!(first == sample_like(&first));
        assert!(h.goto(5) == d && h.current().name == "Schritt 5");
        // Unveränderte Ebenen bleiben zwischen den Schritten dieselben.
        let (a, b) = (h.doc(1).unwrap(), h.doc(2).unwrap());
        assert!(Arc::ptr_eq(&a.layers[1].pixels, &b.layers[1].pixels));
        assert!(h.bytes() < 1 << 20);
    }
    fn sample_like(d: &Document) -> Document {
        let mut s = sample();
        for (a, b) in s.layers.iter_mut().zip(&d.layers) {
            a.id = b.id;
        }
        (s.active, s.selected) = (d.active, d.selected.clone());
        s
    }

    #[test]
    fn a_history_survives_closing() {
        let dir = std::env::temp_dir().join(format!("pixelflop-hist-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.verlauf");
        let mut d = sample();
        let mut h = History::new("Neu", d.clone());
        for i in 1..5u8 {
            paint(&mut d, 1, i);
            h.push(&format!("Schritt {i}"), &d);
        }
        let file = project::encode(&d).unwrap();
        let mark = fingerprint(&file);
        h.archive().write(&p, &mark, u64::MAX).unwrap();
        assert!(Archive::read(&p, "andere Datei").is_err());
        let fresh = project::decode(&file).unwrap();
        let id = fresh.layers[1].id;
        let mut back = History::restore(Archive::read(&p, &mark).unwrap(), fresh);
        assert_eq!((back.entries.len(), back.pos, back.current().name.as_str(), back.can_redo()), (5, 4, "Schritt 4", false));
        let two = back.goto(2);
        assert_eq!(two.layer(id).unwrap().pixels.get(5, 5), [2; 4]);
        assert_eq!(two.layers[1].mask.as_ref().unwrap().data.data[0], 200);
        assert_eq!(back.goto(4).layers[1].pixels.get(5, 5), [4; 4]);
        // Mit wenig Platz bleiben die jüngsten Schritte.
        h.archive().write(&p, &mark, 1).unwrap();
        assert_eq!(Archive::read(&p, &mark).unwrap().len(), 1);
        std::fs::write(&p, b"PIXELFLOP-VERLAUF1kaputt123456789").unwrap();
        assert!(Archive::read(&p, &mark).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
