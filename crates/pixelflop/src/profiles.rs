//! Farbprofile: Auswahl aus mitgelieferten, im System installierten und geladenen Profilen.

use crate::app::App;
use crate::dialogs::{Dialog, ProfileUse};
use crate::lang::t;
use eframe::egui::*;
use pixelflop_core::color::{self, Intent, Mode, Profile};
use std::path::PathBuf;
use std::sync::Arc;

pub struct Entry {
    pub name: String,
    pub mode: Mode,
    from: Source,
}
enum Source {
    Ready(Arc<Profile>),
    /// Wird erst bei Benutzung ganz gelesen.
    File(PathBuf),
}

/// Übliche Ordner für ICC-Profile; andere Programme legen ihre unter „Application Support“ ab.
fn folders() -> Vec<PathBuf> {
    let home = directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf()).unwrap_or_default();
    let mut v: Vec<PathBuf> = vec![];
    if cfg!(target_os = "macos") {
        v.extend(["/System/Library/ColorSync/Profiles", "/Library/ColorSync/Profiles"].map(PathBuf::from));
        for e in std::fs::read_dir("/Library/Application Support").into_iter().flatten().flatten() {
            let p = e.path().join("Color/Profiles");
            v.extend([p.join("Recommended"), p]);
        }
        v.push(home.join("Library/ColorSync/Profiles"));
    } else if cfg!(windows) {
        let win = std::env::var_os("WINDIR").map_or_else(|| PathBuf::from("C:/Windows"), PathBuf::from);
        v.push(win.join("System32/spool/drivers/color"));
    } else {
        v.extend(["/usr/share/color/icc", "/usr/share/color/icc/colord", "/usr/share/color/icc/ghostscript", "/usr/local/share/color/icc", "/var/lib/colord/icc"].map(PathBuf::from));
        v.push(home.join(".local/share/icc"));
        v.push(home.join(".color/icc"));
    }
    v
}

impl App {
    fn scan_profiles(&mut self) {
        if !self.profiles.is_empty() {
            return;
        }
        self.profiles = color::builtins().into_iter().map(|p| Entry { name: p.name.clone(), mode: p.mode, from: Source::Ready(p) }).collect();
        let mut found = vec![];
        for f in folders().into_iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()).map(|e| e.path()) {
            let ext = pixelflop_core::io::extension(&f);
            if !matches!(ext.as_str(), "icc" | "icm") || f.metadata().is_ok_and(|m| m.len() > 20 << 20) {
                continue;
            }
            if let Some((name, mode)) = std::fs::read(&f).ok().and_then(|b| Profile::peek(&b)) {
                found.push(Entry { name, mode, from: Source::File(f) });
            }
        }
        found.sort_by_key(|e| e.name.to_lowercase());
        for e in found {
            if !self.profiles.iter().any(|p| p.name == e.name) {
                self.profiles.push(e);
            }
        }
    }
    /// Platz eines Profils in der Liste; unbekannte, etwa aus einer Datei, kommen dazu.
    pub fn profile_index(&mut self, p: &Arc<Profile>) -> usize {
        self.scan_profiles();
        let hit = self.profiles.iter().position(|e| match &e.from {
            Source::Ready(q) => q == p,
            Source::File(_) => e.name == p.name && e.mode == p.mode,
        });
        hit.unwrap_or_else(|| {
            self.profiles.push(Entry { name: p.name.clone(), mode: p.mode, from: Source::Ready(p.clone()) });
            self.profiles.len() - 1
        })
    }
    pub fn profile_at(&mut self, i: usize) -> Option<Arc<Profile>> {
        self.scan_profiles();
        let e = self.profiles.get_mut(i)?;
        if let Source::File(f) = &e.from {
            e.from = Source::Ready(Profile::parse(&std::fs::read(f).ok()?)?);
        }
        match &e.from {
            Source::Ready(p) => Some(p.clone()),
            Source::File(_) => None,
        }
    }
    pub fn profile_named(&mut self, name: &str) -> Option<Arc<Profile>> {
        self.scan_profiles();
        let i = self.profiles.iter().position(|p| p.name == name)?;
        self.profile_at(i)
    }
    pub fn profile_names(&mut self, m: Mode) -> Vec<String> {
        self.scan_profiles();
        self.profiles.iter().filter(|p| p.mode == m).map(|p| p.name.clone()).collect()
    }
    /// Auswahlliste, auf Wunsch nur für ein Farbmodell. `usize::MAX` heißt Standardprofil.
    pub fn profile_choice(&mut self, ui: &mut Ui, sel: &mut usize, only: Option<Mode>, width: f32) {
        self.scan_profiles();
        if *sel == usize::MAX {
            *sel = self.profile_index(&color::default_for(only.unwrap_or_default()));
        }
        let cur = self.profiles.get(*sel).map_or("", |p| p.name.as_str());
        ComboBox::from_id_salt("profile").width(width).selected_text(cur).truncate().height(320.0).show_ui(ui, |ui| {
            for m in [Mode::Rgb, Mode::Cmyk, Mode::Gray, Mode::Lab].into_iter().filter(|m| only.is_none_or(|o| o == *m)) {
                if only.is_none() {
                    crate::widgets::section(ui, m.name());
                }
                for (i, p) in self.profiles.iter().enumerate().filter(|p| p.1.mode == m) {
                    ui.selectable_value(sel, i, &p.name);
                }
            }
        });
    }
    /// Lädt ein Profil über den Systemdialog und liefert seinen Platz in der Liste.
    pub fn load_profile(&mut self) -> Option<usize> {
        let f = rfd::FileDialog::new().set_title(t("Farbprofil laden", "Load Color Profile")).add_filter("ICC", &["icc", "icm"]).pick_file()?;
        match std::fs::read(&f).ok().and_then(|b| Profile::parse(&b)) {
            Some(p) => Some(self.profile_index(&p)),
            None => {
                self.error(t("Das ist kein brauchbares Farbprofil für RGB oder CMYK.", "This is not a usable color profile for RGB or CMYK."));
                None
            }
        }
    }

    pub fn open_profile(&mut self, what: ProfileUse) {
        let Some(d) = self.d() else { return };
        let (p, intent) = match what {
            ProfileUse::Assign => (d.doc.color.profile(), Intent::default()),
            ProfileUse::Convert => (d.doc.color.profile(), Intent::Perceptual),
            ProfileUse::Proof => d.proof_for.clone(),
        };
        let sel = self.profile_index(&p);
        self.dialog = Some(Dialog::Profile { what, sel, intent });
    }
    pub fn use_profile(&mut self, what: ProfileUse, p: Arc<Profile>, intent: Intent) {
        match what {
            ProfileUse::Assign => {
                if !self.edit(t("Profil zuweisen", "Assign Profile"), |d, _| d.assign_profile(p)) {
                    self.error(t("Zuweisen geht nur mit einem Profil desselben Farbmodus.", "Only a profile of the same color mode can be assigned."));
                }
            }
            ProfileUse::Convert => {
                let Some(d) = self.d() else { return };
                if d.doc.depth == 32 && !matches!(p.mode, Mode::Rgb | Mode::Gray) {
                    self.error(t("In 32 Bit geht das nicht. Bitte zuerst über Bild > Modus auf 16 Bit wechseln.", "Not possible in 32 bits. Please switch to 16 bits via Image > Mode first."));
                    return;
                }
                let (mut doc, comp, uid, id) = (d.doc.clone(), d.comp.clone(), d.uid, d.hist.current().id);
                let name = t("In Profil umwandeln", "Convert to Profile");
                self.spawn(name, move || {
                    doc.change_mode(p, intent, &comp, t("Hintergrund", "Background"));
                    Box::new(move |a: &mut App| a.replace_doc(uid, id, doc, name))
                });
            }
            ProfileUse::Proof => {
                if let Some(d) = self.dm() {
                    d.proof_for = (p, intent);
                    d.proofing = true;
                    d.touch_all();
                }
            }
        }
    }
}
