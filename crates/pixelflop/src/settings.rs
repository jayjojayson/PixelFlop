//! Einstellungen, die zwischen den Starts erhalten bleiben.

use crate::design::{Design, Look};
use crate::lang::Lang;
use crate::theme::Theme;
use pixelflop_core::paint::Brush;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    /// Ohne Wert gilt die Sprache des Systems.
    pub lang: Option<Lang>,
    /// So hieß die Einstellung bis 0.2.1.
    #[serde(skip_serializing)]
    pub german: Option<bool>,
    pub look: Look,
    pub designs: Vec<Design>,
    /// Hell und dunkel wie im System, mit je einem Theme.
    pub follow_system: bool,
    pub day: Theme,
    pub night: Theme,
    pub ui_scale: f32,
    pub check_updates: bool,
    /// Letzte Prüfung in Sekunden seit 1970.
    pub last_check: u64,
    pub skip_version: String,
    pub recent: Vec<PathBuf>,
    /// So viele davon zeigt die Startseite; 0 blendet sie aus.
    pub recent_shown: usize,
    /// Die Einführung steht noch aus.
    pub intro: bool,
    /// Nach einem Update wieder zu öffnende Dateien.
    pub reopen: Vec<PathBuf>,
    pub rulers: bool,
    pub grid: bool,
    pub guides: bool,
    pub snap: bool,
    pub pixel_grid: bool,
    pub grid_size: u32,
    pub autosave_minutes: u32,
    pub history_steps: usize,
    /// Ebenen für die Anzeige auf der Grafikkarte zusammenrechnen.
    pub gpu: bool,
    pub memory: crate::memory::Memory,
    /// Die Drehgeste dreht die Ansicht.
    pub turn_gesture: bool,
    pub mouse: crate::mouse::Mouse,
    /// Profil des Monitors: leer vom System, „-“ keins, sonst der Name.
    pub monitor: String,
    /// Ausgeschaltete Erweiterungen nach Dateinamen.
    pub ext_off: Vec<String>,
    /// Vorlagen für Zeichnungsblätter und die Vorgabe für neue.
    pub sheets: Vec<(String, pixelflop_cad::sheet::Setup)>,
    pub sheet: Option<pixelflop_cad::sheet::Setup>,
    /// Menüs auf dem Mac auch im Fenster zeigen.
    pub window_menu: bool,
    pub swatches: Vec<[u8; 3]>,
    /// Eigene Pinsel und Formen bis 0.2.4, seitdem in der Vorgabensammlung.
    #[serde(skip_serializing)]
    pub brushes: Vec<(String, Brush)>,
    pub sidebar: f32,
    /// Anordnung der Paneele und gesicherte Arbeitsbereiche.
    pub panels: crate::dock::Arrange,
    pub workspaces: Vec<(String, crate::dock::Arrange)>,
    /// Eigene Tastenkürzel nach Befehl, leer heißt ohne; Werkzeuge beginnen mit „Tool.“.
    pub keys: std::collections::BTreeMap<String, String>,
    /// Ausgeblendete Menüpunkte.
    pub hidden: std::collections::BTreeSet<String>,
    /// Eigene Gruppen der Werkzeugleiste.
    pub toolbar: Option<Vec<Vec<crate::tools::Tool>>>,
    /// Farbige Symbole auch in der Leiste selbst. Bis 0.3.5 hieß der Eintrag `tool_colors` und war aus.
    pub color_tools: bool,
    /// Eigene Anordnung der Werkzeugleiste im 3D-Bereich nach Gruppe.
    pub ribbon: std::collections::BTreeMap<String, crate::cad::ribbon::Strip>,
    /// Favoriten, kleine Symbole und Startwerte der 3D-Werkzeuge.
    pub ways: crate::cad::ribbon::Ways,
    /// Zeitleiste im 3D-Bereich groß und zusätzlich als Liste am Rand.
    pub steps_large: bool,
    pub steps_list: bool,
    pub fg: [u8; 4],
    pub bg: [u8; 4],
    /// Nur das Nötigste zeigen statt aller Werkzeuge und Befehle.
    pub simple: bool,
    pub ai: crate::ai::AiSettings,
    /// Grenzwerte der Druckprüfung im 3D-Bereich.
    pub print3d: Print3d,
    /// Platten, Stangen und Biegen.
    pub shop: crate::cad::shop::Shop,
    /// 3D-Drucker und Laser oder Schneidplotter.
    pub printer: pixelflop_cad::print::Setup,
    pub beam: pixelflop_cad::laser::Beam,
    pub photo: crate::photos::PhotoSet,
    /// Druckprogramm für die Übergabe; leer nimmt das erste gefundene.
    pub slicer: PathBuf,
    #[serde(skip_serializing)]
    pub shapes: Vec<(String, Vec<pixelflop_core::shape::SubPath>)>,
    /// Zuletzt benutztes Wörterbuch und gemerkte Wörter.
    pub dictionary: String,
    pub words: std::collections::BTreeSet<String>,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Print3d {
    /// Überhang gegen die Senkrechte in Grad, der ohne Stützen hält.
    pub angle: f64,
    /// Bauraum in mm.
    pub room: [f64; 3],
    /// Dünnste druckbare Wand in mm.
    pub wall: f64,
}
impl Default for Print3d {
    fn default() -> Self {
        Self { angle: 45.0, room: [220.0, 220.0, 250.0], wall: 0.8 }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            lang: None,
            german: None,
            look: Look::default(),
            designs: vec![],
            follow_system: false,
            day: Theme::Light,
            night: Theme::Dark,
            ui_scale: 1.0,
            check_updates: true,
            last_check: 0,
            skip_version: String::new(),
            recent: vec![],
            recent_shown: 5,
            intro: false,
            reopen: vec![],
            rulers: true,
            grid: false,
            guides: true,
            snap: true,
            pixel_grid: true,
            grid_size: 50,
            autosave_minutes: 5,
            history_steps: 100,
            gpu: true,
            memory: Default::default(),
            turn_gesture: true,
            mouse: Default::default(),
            monitor: String::new(),
            ext_off: vec![],
            sheets: vec![],
            sheet: None,
            window_menu: true,
            swatches: default_swatches(),
            brushes: vec![],
            sidebar: 300.0,
            panels: Default::default(),
            workspaces: vec![],
            keys: Default::default(),
            hidden: Default::default(),
            toolbar: None,
            color_tools: true,
            ribbon: Default::default(),
            ways: Default::default(),
            steps_large: false,
            steps_list: false,
            fg: [0, 0, 0, 255],
            bg: [255, 255, 255, 255],
            simple: false,
            ai: Default::default(),
            print3d: Default::default(),
            shop: Default::default(),
            printer: Default::default(),
            beam: Default::default(),
            photo: Default::default(),
            slicer: PathBuf::new(),
            shapes: vec![],
            dictionary: String::new(),
            words: Default::default(),
        }
    }
}

fn default_swatches() -> Vec<[u8; 3]> {
    let hex = [
        0x000000, 0x3a3f4b, 0x6b7280, 0xa3a9b6, 0xd7dbe3, 0xffffff, 0x7f1d1d, 0xdc2626, 0xf87171, 0xf0509a, 0xf9a8d4, 0xff9f43, 0xfbbf24, 0xfde68a, 0x365314, 0x16a34a, 0x3ecf8e, 0xa7f3d0, 0x0e7490,
        0x22d3ee, 0xa5f3fc, 0x1e3a8a, 0x4f8cff, 0xbfdbfe, 0x4c1d95, 0xa855f7, 0xddd6fe, 0x78350f, 0xb45309, 0xe7c9a5,
    ];
    hex.iter().map(|h: &u32| [(h >> 16) as u8, (h >> 8) as u8, *h as u8]).collect()
}

pub struct Dirs {
    pub config: PathBuf,
    /// Sicherungen und heruntergeladene Updates.
    pub data: PathBuf,
}
static HOME: OnceLock<PathBuf> = OnceLock::new();
/// Legt einen eigenen Ordner fest, bevor zum ersten Mal gelesen wird.
pub fn use_home(p: PathBuf) {
    let _ = HOME.set(p.clone());
    OWN_HOME.with(|h| *h.borrow_mut() = Some(p));
}
thread_local! {
    /// Geht vor, damit gleichzeitige Tests getrennte Ordner haben können.
    static OWN_HOME: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}
pub fn dirs() -> Option<Dirs> {
    // Tests und portable Nutzung können einen eigenen Ordner vorgeben.
    if let Some(p) = OWN_HOME.with(|h| h.borrow().clone()).or_else(|| HOME.get().cloned()).or_else(|| std::env::var_os("PIXELFLOP_HOME").map(PathBuf::from)) {
        return Some(Dirs { config: p.clone(), data: p });
    }
    let d = directories::ProjectDirs::from("", "", "PixelFlop")?;
    Some(Dirs { config: d.config_dir().into(), data: d.data_local_dir().into() })
}

impl Settings {
    pub fn load() -> Self {
        let s: Option<Settings> = dirs().and_then(|d| std::fs::read(d.config.join("settings.json")).ok()).and_then(|b| serde_json::from_slice(&b).ok());
        // Ohne Datei ist es der erste Start.
        let mut s = s.unwrap_or_else(|| Settings { intro: true, ..Default::default() });
        s.lang = s.lang.or(s.german.take().map(|g| if g { Lang::De } else { Lang::En }));
        s.look.clean();
        s.panels.clean();
        s.mouse.clean();
        s.designs.iter_mut().for_each(|d| d.look.clean());
        s.ui_scale = s.ui_scale.clamp(0.7, 2.0);
        s.sidebar = s.sidebar.clamp(240.0, 520.0);
        s.history_steps = s.history_steps.clamp(5, 1000);
        s.grid_size = s.grid_size.max(2);
        s.recent_shown = s.recent_shown.min(crate::start::MOST);
        s
    }
    pub fn save(&self) {
        let Some(d) = dirs() else { return };
        let _ = std::fs::create_dir_all(&d.config);
        if let Ok(b) = serde_json::to_vec_pretty(self) {
            let _ = pixelflop_core::io::write_atomic(&d.config.join("settings.json"), &b);
        }
    }
    pub fn add_recent(&mut self, p: &std::path::Path) {
        self.recent.retain(|r| r != p);
        self.recent.insert(0, p.into());
        self.recent.truncate(crate::start::KEPT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_keep_their_language() {
        let d = std::env::temp_dir().join(format!("pixelflop-set-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("settings.json"), r#"{"theme":"litedark","german":false,"ui_scale":1.1}"#).unwrap();
        OWN_HOME.with(|h| *h.borrow_mut() = Some(d.clone()));
        let s = Settings::load();
        assert!(s.lang == Some(Lang::En) && s.theme == Theme::LiteDark && s.look == Look::default());
        s.save();
        assert!(!std::fs::read_to_string(d.join("settings.json")).unwrap().contains("german"));
        assert_eq!(Settings::load().lang, Some(Lang::En));
        let _ = std::fs::remove_dir_all(&d);
    }
}
