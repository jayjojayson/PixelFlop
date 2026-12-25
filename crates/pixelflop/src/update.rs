//! Update-Hinweis, Herunterladen und Übergabe an das Installationsprogramm.

use crate::app::App;
use crate::dialogs::{After, Dialog};
use crate::icons::{self, Icon};
use crate::lang::{de, msg, t};
use crate::settings::dirs;
use crate::theme::{semibold, tk};
use crate::widgets::{hint, primary};
use eframe::egui::*;
use pixelflop_update::{Client, InstallKind, Outcome, Release, detect, launch_installer, take_outcome};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Default)]
pub enum State {
    #[default]
    Idle,
    Checking,
    Loading { done: Arc<AtomicU64>, total: u64, cancel: Arc<AtomicBool> },
    Ready(PathBuf),
}
#[derive(Default)]
pub struct Updater {
    pub state: State,
    pub release: Option<Release>,
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl App {
    pub fn update_startup(&mut self) {
        let dir = dirs().map(|d| d.data);
        match dir.as_deref().and_then(take_outcome) {
            Some(Outcome::Installed) => self.toast(format!("{} {VERSION}.", t("Update installiert. Das ist PixelFlop", "Update installed. This is PixelFlop"))),
            Some(Outcome::Failed) => self.error(t("Das Update konnte nicht installiert werden. Die bisherige Version läuft weiter.", "The update could not be installed. The previous version keeps running.")),
            None => {}
        }
        // Reste früherer Downloads entfernen.
        if let Some(d) = dir {
            let _ = std::fs::remove_dir_all(d.join("updates"));
        }
        if self.set.check_updates && now().saturating_sub(self.set.last_check) > 3600 {
            self.check_updates(false);
        }
    }
    /// Läuft die App tagelang, wird einmal täglich nachgesehen.
    pub fn update_tick(&mut self) {
        if self.set.check_updates && self.set.last_check > 0 && now().saturating_sub(self.set.last_check) > 86_400 {
            self.check_updates(false);
        }
    }

    pub fn check_updates(&mut self, manual: bool) {
        if !matches!(self.upd.state, State::Idle) {
            if manual {
                self.dialog = Some(Dialog::Update);
            }
            return;
        }
        self.upd.state = State::Checking;
        self.set.last_check = now();
        self.spawn(t("Suche nach Updates", "Checking for updates"), move || {
            let r = Client::default().check(VERSION, &detect());
            Box::new(move |a: &mut App| {
                a.upd.state = State::Idle;
                match r {
                    Ok(Some(r)) => {
                        let skip = !manual && a.set.skip_version == r.version;
                        let v = r.version.clone();
                        a.upd.release = Some(r);
                        if !skip {
                            // Nicht in laufende Arbeit platzen: Hinweis im Kopfbereich, Dialog nur auf Klick.
                            if manual {
                                a.dialog = Some(Dialog::Update);
                            } else {
                                a.toast(format!("PixelFlop {v} {}", t("ist verfügbar. Oben rechts installieren.", "is available. Install it at the top right.")));
                            }
                        } else {
                            a.upd.release = None;
                        }
                    }
                    Ok(None) if manual => a.toast(format!("PixelFlop {VERSION} {}", t("ist aktuell.", "is up to date."))),
                    Err(e) if manual => a.error(msg(e.message(de()))),
                    // Ohne Netz soll die stille Prüfung niemanden stören.
                    _ => {}
                }
            })
        });
    }

    pub fn update_badge(&mut self, ui: &mut Ui) {
        let Some(r) = &self.upd.release else { return };
        let k = tk();
        let text = match &self.upd.state {
            State::Loading { done, total, .. } => {
                ui.ctx().request_repaint_after_secs(0.2);
                format!("{:.0} %", done.load(Ordering::Relaxed) as f32 * 100.0 / (*total).max(1) as f32)
            }
            State::Ready(_) => t("Update installieren", "Install update").into(),
            _ => format!("Update {}", r.version),
        };
        let g = ui.painter().layout_no_wrap(text.clone(), semibold(11.5), k.text);
        let (rr, s) = ui.allocate_exact_size(vec2(g.size().x + 34.0, 25.0), Sense::click());
        s.widget_info(|| WidgetInfo::labeled(Role::Button, true, &text));
        ui.painter().rect(rr, 12.5, if s.hovered() { k.panel3 } else { k.soft }, Stroke::new(1.0, k.accent), StrokeKind::Inside);
        icons::paint(ui.painter(), Rect::from_center_size(rr.left_center() + vec2(15.0, 0.0), Vec2::splat(14.0)), Icon::Download, k.accent2);
        ui.painter().galley(pos2(rr.min.x + 26.0, rr.center().y - g.size().y / 2.0), g, k.text);
        if s.clicked() {
            self.finish_modes();
            self.dialog = Some(Dialog::Update);
        }
    }

    /// Inhalt des Update-Dialogs. Gibt zurück, ob er offen bleibt.
    pub fn update_ui(&mut self, ui: &mut Ui) -> bool {
        let k = tk();
        let Some(r) = self.upd.release.clone() else {
            hint(ui, t("Suche nach Updates …", "Checking for updates…"));
            return !ui.button(t("Schließen", "Close")).clicked();
        };
        let mut open = true;
        ui.label(RichText::new(format!("PixelFlop {} {}", r.version, t("ist da", "is here"))).font(semibold(17.0)));
        hint(ui, &format!("{} {VERSION}", t("Installiert ist Version", "Installed version:")));
        ui.add_space(6.0);
        if !r.notes.trim().is_empty() {
            Frame::new().fill(k.panel3.gamma_multiply(0.6)).corner_radius(k.rad(0.8)).inner_margin(10.0).show(ui, |ui| {
                ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    notes(ui, &r.notes);
                });
            });
            ui.add_space(8.0);
        }
        let manual = r.asset.is_none();
        match &self.upd.state {
            State::Loading { done, total, cancel } => {
                let n = done.load(Ordering::Relaxed);
                ui.add(ProgressBar::new(n as f32 / (*total).max(1) as f32).text(format!("{:.1} / {:.1} MB", n as f32 / 1e6, *total as f32 / 1e6)).corner_radius(k.rad(0.6)));
                ui.ctx().request_repaint_after_secs(0.1);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(t("Abbrechen", "Cancel")).clicked() {
                        cancel.store(true, Ordering::Relaxed);
                    }
                    if ui.button(t("Im Hintergrund laden", "Download in Background")).clicked() {
                        open = false;
                    }
                });
            }
            State::Ready(_) => {
                ui.label(t("Das Paket ist geprüft. PixelFlop wird beendet, aktualisiert und neu gestartet.", "The package is verified. PixelFlop will quit, update and restart."));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if primary(ui, t("Installieren und neu starten", "Install and Restart")).clicked() {
                        self.close_next(After::Update);
                        open = false;
                    }
                    if ui.button(t("Später", "Later")).clicked() {
                        open = false;
                    }
                });
            }
            _ => {
                ui.label(if manual {
                    t("Diese Kopie kann sich nicht selbst aktualisieren, zum Beispiel weil sie nicht installiert ist. Lade das Paket von der Release-Seite.", "This copy cannot update itself, for example because it is not installed. Get the package from the release page.")
                } else {
                    t("Nach deiner Bestätigung wird das Paket geladen und geprüft. Danach wird PixelFlop beendet, aktualisiert und neu gestartet.", "After you confirm, the package is downloaded and verified. PixelFlop then quits, updates and restarts.")
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if manual {
                        if primary(ui, t("Release-Seite öffnen", "Open Release Page")).clicked() {
                            ui.ctx().open_url(OpenUrl::new_tab(&r.page));
                            open = false;
                        }
                    } else if primary(ui, t("Jetzt aktualisieren", "Update Now")).clicked() {
                        self.download_update(r.clone());
                    }
                    if ui.button(t("Später", "Later")).clicked() {
                        open = false;
                    }
                    if ui.button(t("Diese Version überspringen", "Skip This Version")).clicked() {
                        self.set.skip_version = r.version.clone();
                        self.set.save();
                        self.upd.release = None;
                        open = false;
                    }
                });
            }
        }
        open
    }

    fn download_update(&mut self, r: Release) {
        let Some(dir) = dirs().map(|d| d.data.join("updates")) else { return };
        let (done, cancel) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        self.upd.state = State::Loading { done: done.clone(), total: r.asset.as_ref().map_or(1, |a| a.size), cancel: cancel.clone() };
        self.spawn(t("Lade Update", "Downloading update"), move || {
            let res = Client::default().download(&r, &dir, &|n, _| done.store(n, Ordering::Relaxed), &cancel);
            Box::new(move |a: &mut App| match res {
                Ok(p) => {
                    a.upd.state = State::Ready(p);
                    // Hat jemand den Dialog offen gelassen, geht es nach der Bestätigung direkt weiter.
                    if matches!(a.dialog, Some(Dialog::Update)) {
                        a.dialog = None;
                        a.close_next(After::Update);
                    } else {
                        a.toast(t("Das Update ist bereit. Oben rechts installieren.", "The update is ready. Install it at the top right."));
                    }
                }
                Err(e) => {
                    a.upd.state = State::Idle;
                    if !matches!(e, pixelflop_update::Error::Cancelled) {
                        a.error(msg(e.message(de())));
                    }
                }
            })
        });
    }

    /// Letzter Schritt: Helfer starten und beenden. Offene Dateien kommen nach dem Neustart zurück.
    pub fn install_update(&mut self) {
        let State::Ready(pkg) = &self.upd.state else { return };
        let Some(dir) = dirs().map(|d| d.data) else { return };
        match launch_installer(&detect(), pkg, &dir) {
            Ok(()) => {
                self.set.reopen = self.docs.iter().filter_map(|d| d.path.clone()).chain(self.cad.docs.iter().filter_map(|d| d.path.clone())).collect();
                self.set.save();
                self.exit();
            }
            Err(e) => {
                self.upd.state = State::Idle;
                self.error(msg(e.message(de())));
            }
        }
    }
    pub fn install_text() -> &'static str {
        match detect() {
            InstallKind::Manual => t("Nicht installiert, Updates nur als Hinweis", "Not installed, updates as a notice only"),
            _ => t("Updates werden auf Wunsch direkt installiert", "Updates install directly on request"),
        }
    }
}

/// Die Release-Notizen kommen als Markdown; Überschriften und Listen genügen.
fn notes(ui: &mut Ui, s: &str) {
    for l in s.lines().take(200) {
        let l = l.trim_end();
        let plain = l.replace("**", "").replace('`', "");
        if let Some(h) = plain.trim_start().strip_prefix('#') {
            ui.label(RichText::new(h.trim_start_matches('#').trim()).font(semibold(13.0)));
        } else if let Some(i) = plain.trim_start().strip_prefix("- ").or_else(|| plain.trim_start().strip_prefix("* ")) {
            ui.label(format!("•  {i}"));
        } else if !plain.trim().is_empty() {
            ui.label(plain);
        }
    }
}
