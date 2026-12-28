//! Arbeitsspeicher, Auslagerungsordner und aufgehobene Protokolle samt ihren Einstellungen.

use crate::app::App;
use crate::dialogs::field;
use crate::lang::t;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::document::Document;
use pixelflop_core::history::{Archive, History, fingerprint};
use pixelflop_core::swap;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// Anteil des Arbeitsspeichers für Bilder in Prozent.
    pub share: u32,
    /// Ordner für Auslagerungsdateien, leer nimmt den des Systems.
    pub scratch: PathBuf,
    /// Protokoll gespeicherter Bilder nach dem Schließen behalten?
    pub keep: bool,
    /// Platz für alle aufgehobenen Protokolle in GB.
    pub room: u32,
}
impl Default for Memory {
    fn default() -> Self {
        Self { share: 60, scratch: PathBuf::new(), keep: true, room: 2 }
    }
}
impl Memory {
    /// Gibt die Grenzen an den Kern weiter.
    pub fn apply(&self) {
        let total = pixelflop_sys::swap::memory().unwrap_or(8 << 30);
        let limit = total / 100 * u64::from(self.share.clamp(10, 90));
        let dir = Some(self.scratch.clone()).filter(|d| d.is_dir());
        swap::setup(usize::try_from(limit).unwrap_or(usize::MAX), dir);
    }
}

pub(crate) fn folder() -> Option<PathBuf> {
    crate::settings::dirs().map(|d| d.data.join("history"))
}
fn place(file: &Path, dir: &Path) -> PathBuf {
    dir.join(format!("{}.history", fingerprint(file.to_string_lossy().as_bytes())))
}
fn kept(dir: Option<PathBuf>) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
    let list = dir.and_then(|d| std::fs::read_dir(d).ok());
    list.into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "history")).filter_map(|e| Some((e.path(), e.metadata().ok()?.len(), e.metadata().ok()?.modified().ok()?))).collect()
}
/// Hebt ein Protokoll auf und räumt die ältesten weg, wenn es zu viele werden.
pub fn store(a: Archive, file: &Path, dir: &Path, room: u64) -> pixelflop_core::io::Result<()> {
    let p = place(file, dir);
    std::fs::create_dir_all(dir)?;
    a.write(&p, &fingerprint(&std::fs::read(file)?), room / 2)?;
    let mut list = kept(Some(dir.into()));
    list.sort_by_key(|f| std::cmp::Reverse(f.2));
    let mut sum = 0;
    for (q, n, _) in list {
        sum += n;
        if sum > room && q != p {
            let _ = std::fs::remove_file(q);
        }
    }
    Ok(())
}
/// Holt das Protokoll zu einer Datei, wenn sie sich seitdem nicht verändert hat.
pub fn recall(file: &Path, dir: &Path) -> Option<Archive> {
    let p = Some(place(file, dir)).filter(|p| p.is_file())?;
    Archive::read(&p, &fingerprint(&std::fs::read(file).ok()?)).ok().filter(|a| a.len() > 1)
}

impl App {
    /// Hebt das Protokoll eines eben gespeicherten Bilds im Hintergrund auf.
    pub(crate) fn keep_history(&mut self, i: usize) {
        let (keep, room) = (self.set.memory.keep, u64::from(self.set.memory.room) << 30);
        let Some(d) = self.docs.get_mut(i).filter(|_| keep) else { return };
        let Some(p) = d.path.clone().filter(|_| d.hist.can_undo()) else { return };
        let Some(dir) = folder() else { return };
        let a = d.hist.archive();
        self.spawn(t("Protokoll wird aufgehoben", "Keeping the history"), move || {
            let r = store(a, &p, &dir, room);
            Box::new(move |a: &mut App| {
                if r.is_err() {
                    a.error(t("Das Bild ist gespeichert, sein Protokoll ließ sich nicht aufheben.", "The image is saved, but its history could not be kept."));
                }
            })
        });
    }
    /// Setzt ein aufgehobenes Protokoll in das zuletzt geöffnete Bild ein.
    pub(crate) fn resume(&mut self, a: Archive) {
        let steps = self.set.history_steps;
        let Some(d) = self.dm() else { return };
        let doc: Document = d.doc.clone();
        d.hist = History::restore(a, doc);
        d.hist.max_steps = steps;
        d.saved = Some(d.hist.current().id);
        d.after_change();
    }
    /// Meldet Protokollschritte, die sich nicht mehr vollständig lesen ließen.
    pub(crate) fn check_history(&mut self) {
        if pixelflop_core::pack::broken() {
            self.error(t("Ein Teil dieses Protokollschritts ließ sich nicht mehr lesen und bleibt leer.", "Part of this history state could not be read and stays empty."));
        }
    }

    pub(crate) fn prefs_memory(&mut self, ui: &mut Ui) {
        let before = self.set.memory.clone();
        crate::prefs::part(ui, t("Speicher", "Memory"), |ui| self.memory_ui(ui));
        crate::prefs::part(ui, t("Protokoll", "History"), |ui| self.kept_ui(ui));
        if self.set.memory != before {
            self.set.memory.apply();
        }
    }
    fn memory_ui(&mut self, ui: &mut Ui) {
        let total = pixelflop_sys::swap::memory().unwrap_or_default() as f64 / (1u64 << 30) as f64;
        field(ui, t("Für Bilder", "For Images"), |ui| {
            ui.add(DragValue::new(&mut self.set.memory.share).range(10..=90).suffix(" %"));
            hint(ui, &format!("{:.0} / {total:.0} GB", total * f64::from(self.set.memory.share) / 100.0));
        });
        field(ui, t("Auslagern nach", "Scratch Folder"), |ui| {
            let m = &mut self.set.memory;
            let name = if m.scratch.as_os_str().is_empty() { t("Ordner des Systems", "System folder").to_string() } else { m.scratch.display().to_string() };
            let label = if name.chars().count() > 34 { format!("…{}", name.chars().rev().take(33).collect::<Vec<_>>().into_iter().rev().collect::<String>()) } else { name.clone() };
            if ui.button(label).on_hover_text(&name).clicked() {
                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                    m.scratch = d;
                }
            }
            if !m.scratch.as_os_str().is_empty() && ui.button(t("Zurücksetzen", "Reset")).clicked() {
                m.scratch = PathBuf::new();
            }
        });
        let [ram, disk] = swap::used().map(|n| n as f64 / (1 << 20) as f64);
        hint(ui, &format!("{} {ram:.0} MB · {} {disk:.0} MB", t("Belegt:", "In use:"), t("ausgelagert:", "swapped:")));
        hint(ui, t("Reicht der Arbeitsspeicher nicht, liegen weitere Pixel auf der Festplatte. Ein schnelles, internes Laufwerk eignet sich am besten.", "When memory runs out, further pixels are kept on disk. A fast internal drive works best."));
    }
    fn kept_ui(&mut self, ui: &mut Ui) {
        field(ui, t("Länge", "Length"), |ui| {
            if ui.add(DragValue::new(&mut self.set.history_steps).range(5..=1000).suffix(t(" Schritte", " steps"))).changed() {
                let n = self.set.history_steps;
                self.docs.iter_mut().for_each(|d| d.hist.max_steps = n);
            }
        });
        ui.checkbox(&mut self.set.memory.keep, t("Protokoll gespeicherter Bilder nach dem Schließen behalten", "Keep the history of saved images after closing"));
        hint(ui, t("Gilt für PixelFlop-Projekte und bleibt auf diesem Computer. Wer eine Projektdatei weitergibt, gibt das Protokoll nicht mit.", "Applies to PixelFlop projects and stays on this computer. Sharing a project file does not share its history."));
        ui.horizontal(|ui| {
            ui.add_enabled_ui(self.set.memory.keep, |ui| {
                ui.label(t("Höchstens", "At most"));
                ui.add(DragValue::new(&mut self.set.memory.room).range(1..=100).suffix(" GB"));
            });
            let id = Id::unique("history-size");
            let now = ui.input(|i| i.time);
            let old: Option<(f64, usize, u64)> = ui.data(|d| d.get_temp(id));
            let (at, n, size) = old.filter(|o| now - o.0 < 2.0).unwrap_or_else(|| {
                let l = kept(folder());
                (now, l.len(), l.iter().map(|f| f.1).sum())
            });
            ui.data_mut(|d| d.insert_temp(id, (at, n, size)));
            if ui.add_enabled(n > 0, Button::new(t("Aufgehobene löschen", "Delete Kept Histories"))).clicked() {
                kept(folder()).into_iter().for_each(|f| _ = std::fs::remove_file(f.0));
                ui.data_mut(|d| d.remove::<(f64, usize, u64)>(id));
            }
            hint(ui, &format!("{n} · {:.0} MB", size as f64 / (1 << 20) as f64));
        });
    }
}
