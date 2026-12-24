//! Protokoll. Jeder Schritt ist ein vollständiges Dokument, dessen Pixel sich die Schritte teilen.

use crate::document::Document;
use std::collections::HashSet;
use std::sync::Arc;

pub struct Entry {
    pub name: String,
    pub doc: Document,
    /// Unveränderliche Kennung, um den gespeicherten Stand wiederzufinden.
    pub id: u64,
}

pub struct History {
    pub entries: Vec<Entry>,
    pub pos: usize,
    pub max_steps: usize,
    pub max_bytes: usize,
    next: u64,
}

impl History {
    pub fn new(name: &str, doc: Document) -> Self {
        Self { entries: vec![Entry { name: name.into(), doc, id: 0 }], pos: 0, max_steps: 100, max_bytes: 2 << 30, next: 1 }
    }
    pub fn push(&mut self, name: &str, doc: &Document) {
        self.entries.truncate(self.pos + 1);
        self.entries.push(Entry { name: name.into(), doc: doc.clone(), id: self.next });
        self.next += 1;
        self.pos = self.entries.len() - 1;
        while self.entries.len() > 2 && (self.entries.len() > self.max_steps || self.bytes() > self.max_bytes) {
            self.entries.remove(0);
            self.pos -= 1;
        }
    }
    /// Ersetzt den letzten Schritt, wenn er denselben Namen trägt (etwa beim Ziehen eines Reglers).
    pub fn push_merged(&mut self, name: &str, doc: &Document) {
        if self.pos > 0 && self.pos + 1 == self.entries.len() && self.entries[self.pos].name == name {
            self.entries[self.pos] = Entry { name: name.into(), doc: doc.clone(), id: self.next };
            self.next += 1;
        } else {
            self.push(name, doc);
        }
    }
    pub fn current(&self) -> &Entry {
        &self.entries[self.pos]
    }
    pub fn goto(&mut self, i: usize) -> Document {
        self.pos = i.min(self.entries.len() - 1);
        self.current().doc.clone()
    }
    pub fn can_undo(&self) -> bool {
        self.pos > 0
    }
    pub fn can_redo(&self) -> bool {
        self.pos + 1 < self.entries.len()
    }
    /// Speicherbedarf; gemeinsam genutzte Pixel zählen einmal.
    pub fn bytes(&self) -> usize {
        let mut seen = HashSet::new();
        let mut n = 0;
        for e in &self.entries {
            for l in e.doc.all_layers() {
                if seen.insert(Arc::as_ptr(&l.pixels) as usize) {
                    n += l.pixels.data.len();
                }
                if let Some(m) = &l.mask {
                    if seen.insert(Arc::as_ptr(&m.data) as usize) {
                        n += m.data.data.len();
                    }
                }
            }
            if let Some(s) = &e.doc.selection {
                if seen.insert(Arc::as_ptr(s) as usize) {
                    n += s.data.len();
                }
            }
        }
        n
    }
}
