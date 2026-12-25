//! Übergabe an ein installiertes Druckprogramm: suchen, Datei schreiben, öffnen.

use super::{CadDoc, cad_stem};
use crate::app::App;
use crate::files::file_name;
use crate::lang::{de, msg, t};
use eframe::egui::Ui;
use pixelflop_cad::{Error, io as cad_io};
use pixelflop_core::io::write_atomic;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Teile von Dateinamen, an denen sich Druckprogramme erkennen lassen, ohne Leer- und Trennzeichen.
const KNOWN: [&str; 11] = ["prusaslicer", "orcaslicer", "bambustudio", "superslicer", "ultimakercura", "cura", "creality", "anycubicslicer", "elegooslicer", "ideamaker", "simplify3d"];

fn known(name: &str) -> bool {
    let n: String = name.to_lowercase().chars().filter(char::is_ascii_alphanumeric).collect();
    // „Cura“ steckt auch in anderen Wörtern und zählt nur am Anfang.
    KNOWN.iter().any(|k| if *k == "cura" { n.starts_with(k) } else { n.contains(k) }) && !n.contains("uninst")
}
/// Ordner, in denen Programme liegen, und wie tief darin zu suchen ist.
fn places() -> Vec<(PathBuf, usize)> {
    let var = |n: &str| std::env::var_os(n).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        [Some("/Applications".into()), var("HOME").map(|h| h.join("Applications"))].into_iter().flatten().map(|p| (p, 1)).collect()
    } else if cfg!(windows) {
        [var("ProgramFiles"), var("ProgramFiles(x86)"), var("LOCALAPPDATA").map(|p| p.join("Programs"))].into_iter().flatten().map(|p| (p, 2)).collect()
    } else {
        let mut v: Vec<PathBuf> = var("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
        v.push("/var/lib/flatpak/exports/bin".into());
        v.extend(var("HOME").into_iter().flat_map(|h| [h.join(".local/share/flatpak/exports/bin"), h.join("Applications")]));
        v.into_iter().map(|p| (p, 0)).collect()
    }
}
fn scan(dir: &Path, deep: usize, out: &mut Vec<PathBuf>) {
    let Ok(list) = std::fs::read_dir(dir) else { return };
    for p in list.flatten().map(|e| e.path()) {
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let low = name.to_lowercase();
        let fits = if cfg!(target_os = "macos") {
            low.ends_with(".app")
        } else if cfg!(windows) {
            low.ends_with(".exe")
        } else {
            p.is_file()
        };
        if fits {
            if known(&name) && !low.contains("console") && !low.contains("engine") {
                out.push(p);
            }
        } else if deep > 0 && p.is_dir() && (cfg!(target_os = "macos") || deep < 2 || known(&name) || low.contains("prusa") || low.contains("ultimaker")) {
            scan(&p, deep - 1, out);
        }
    }
}
/// Alle gefundenen Druckprogramme nach Namen.
pub fn find() -> Vec<PathBuf> {
    let mut v = vec![];
    places().iter().for_each(|(p, deep)| scan(p, *deep, &mut v));
    v.sort_by_key(|p| label(p).to_lowercase());
    v.dedup_by_key(|p| label(p).to_lowercase());
    v
}
pub fn label(p: &Path) -> String {
    let n = file_name(p);
    let n = [".app", ".exe", ".AppImage"].iter().find_map(|e| n.strip_suffix(e)).unwrap_or(&n).to_string();
    // Flatpak-Namen wie com.prusa3d.PrusaSlicer
    if n.matches('.').count() == 2 && n.is_ascii() && !n.contains(char::is_whitespace) { n.rsplit('.').next().unwrap_or(&n).into() } else { n }
}
fn open(app: &Path, file: &Path) -> std::io::Result<()> {
    let mut c = if cfg!(target_os = "macos") && app.extension().is_some_and(|e| e == "app") {
        let mut c = Command::new("/usr/bin/open");
        c.arg("-a").arg(app).arg(file);
        c
    } else {
        let mut c = Command::new(app);
        c.arg(file);
        c
    };
    let mut c = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    // Einsammeln, sobald das Programm endet, sonst bliebe unter Linux ein toter Eintrag zurück.
    std::thread::spawn(move || c.wait());
    Ok(())
}

impl App {
    /// Eingestelltes oder erstes gefundenes Programm.
    pub fn slicer(&mut self) -> Option<PathBuf> {
        if self.set.slicer.as_os_str().is_empty() || !self.set.slicer.exists() {
            self.set.slicer = self.slicers().first().cloned().unwrap_or_default();
        }
        Some(self.set.slicer.clone()).filter(|p| !p.as_os_str().is_empty())
    }
    fn slicers(&mut self) -> &[PathBuf] {
        self.cad.slicers.get_or_insert_with(find)
    }
    pub fn slicer_pick(&mut self) -> bool {
        let mut f = self.picker().set_title(t("Druckprogramm wählen", "Choose Slicer"));
        if cfg!(target_os = "macos") {
            f = f.set_directory("/Applications");
        } else if cfg!(windows) {
            f = f.add_filter("EXE", &["exe"]);
        }
        let Some(p) = f.pick_file() else { return false };
        self.set.slicer = p;
        self.set.save();
        true
    }
    /// Auswahl des Programms für die Druckereinstellungen.
    pub fn slicer_ui(&mut self, ui: &mut Ui) {
        let mut now = self.slicer().unwrap_or_default();
        let old = now.clone();
        let mut list: Vec<(PathBuf, String)> = self.slicers().iter().map(|p| (p.clone(), label(p))).collect();
        if !now.as_os_str().is_empty() && !list.iter().any(|x| x.0 == now) {
            list.push((now.clone(), label(&now)));
        }
        list.push((PathBuf::new(), t("Anderes Programm …", "Other program…").into()));
        let mut pick = false;
        ui.horizontal(|ui| {
            ui.label(eframe::egui::RichText::new(t("Druckprogramm", "Slicer")).color(crate::theme::tk().muted));
            let shown = if old.as_os_str().is_empty() { t("Keins gefunden", "None found").to_string() } else { label(&old) };
            eframe::egui::ComboBox::from_id_salt("slicer").selected_text(shown).width(140.0).show_ui(ui, |ui| {
                for (p, n) in &list {
                    if ui.selectable_label(*p == old && !p.as_os_str().is_empty(), n).clicked() {
                        if p.as_os_str().is_empty() {
                            pick = true;
                        } else {
                            now = p.clone();
                        }
                    }
                }
            });
        });
        if pick {
            self.slicer_pick();
        } else if now != old {
            self.set.slicer = now;
            self.set.save();
        }
    }
    /// Schreibt die Körper als 3MF und öffnet sie im Druckprogramm. Gedruckt wird erst dort.
    pub fn cad_send(&mut self) {
        let Some(d) = self.m() else { return };
        let parts = d.parts(&d.picked_bodies());
        if parts.is_empty() {
            self.toast(t("Es gibt noch keinen Körper.", "There is no body yet."));
            return;
        }
        let file = target(d);
        if self.slicer().is_none() {
            self.toast(t("Kein Druckprogramm gefunden. Bitte das Programm auswählen.", "No slicer found. Please choose the program."));
            if !self.slicer_pick() {
                return;
            }
        }
        let app = self.set.slicer.clone();
        self.spawn(t("Übergebe an das Druckprogramm", "Sending to the slicer"), move || {
            let fail = |e: String| Error::File(e);
            let r = file.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(|e| fail(e.to_string())).and_then(|()| cad_io::write(&parts, "3mf")).and_then(|b| write_atomic(&file, &b).map_err(|e| fail(e.message(de())))).and_then(|()| open(&app, &file).map_err(|e| fail(e.to_string())));
            Box::new(move |a: &mut App| match r {
                Ok(()) => a.toast(t("Geöffnet in {}", "Opened in {}").replace("{}", &label(&app))),
                Err(e) => a.error(format!("{}: {}", label(&app), msg(e.message(de())))),
            })
        });
    }
}
/// Datei für die Übergabe. Sie liegt im eigenen Ordner, weil abgeschottete Programme den für kurzlebige Dateien nicht sehen.
fn target(d: &CadDoc) -> PathBuf {
    let name: String = cad_stem(&d.title).chars().map(|c| if c.is_alphanumeric() || " -_.".contains(c) { c } else { '_' }).collect();
    crate::settings::dirs().map_or_else(std::env::temp_dir, |d| d.data).join("print").join(format!("{}.3mf", if name.trim().is_empty() { "PixelFlop" } else { name.trim() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slicers_are_recognized() {
        for n in ["PrusaSlicer.app", "Original Prusa Drivers/PrusaSlicer.app", "orca-slicer.exe", "bambu-studio", "UltiMaker Cura.app", "UltiMaker-Cura.exe", "cura", "com.prusa3d.PrusaSlicer"] {
            assert!(known(n), "{n}");
        }
        for n in ["Obscura.app", "Preview.app", "curl", "Uninstall PrusaSlicer.exe", "secura"] {
            assert!(!known(n), "{n}");
        }
        assert_eq!(label(Path::new("/x/com.prusa3d.PrusaSlicer")), "PrusaSlicer");
        assert_eq!(label(Path::new("/x/UltiMaker Cura.app")), "UltiMaker Cura");
    }
}
