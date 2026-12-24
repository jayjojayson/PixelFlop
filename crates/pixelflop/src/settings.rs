//! Einstellungen, die zwischen den Starts erhalten bleiben.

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
    pub german: Option<bool>,
    pub ui_scale: f32,
    pub check_updates: bool,
    /// Letzte Prüfung in Sekunden seit 1970.
    pub last_check: u64,
    pub skip_version: String,
    pub recent: Vec<PathBuf>,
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
    pub swatches: Vec<[u8; 3]>,
    pub brushes: Vec<(String, Brush)>,
    pub sidebar: f32,
    /// Höhenanteile der beiden oberen Paneelgruppen.
    pub split: [f32; 2],
    pub fg: [u8; 4],
    pub bg: [u8; 4],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            german: None,
            ui_scale: 1.0,
            check_updates: true,
            last_check: 0,
            skip_version: String::new(),
            recent: vec![],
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
            swatches: default_swatches(),
            brushes: vec![],
            sidebar: 300.0,
            split: [0.27, 0.27],
            fg: [0, 0, 0, 255],
            bg: [255, 255, 255, 255],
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
    let _ = HOME.set(p);
}
pub fn dirs() -> Option<Dirs> {
    // Tests und portable Nutzung können einen eigenen Ordner vorgeben.
    if let Some(p) = HOME.get().cloned().or_else(|| std::env::var_os("PIXELFLOP_HOME").map(PathBuf::from)) {
        return Some(Dirs { config: p.clone(), data: p });
    }
    let d = directories::ProjectDirs::from("", "", "PixelFlop")?;
    Some(Dirs { config: d.config_dir().into(), data: d.data_local_dir().into() })
}

impl Settings {
    pub fn load() -> Self {
        let s: Option<Settings> = dirs().and_then(|d| std::fs::read(d.config.join("settings.json")).ok()).and_then(|b| serde_json::from_slice(&b).ok());
        let mut s = s.unwrap_or_default();
        s.ui_scale = s.ui_scale.clamp(0.7, 2.0);
        s.sidebar = s.sidebar.clamp(240.0, 520.0);
        s.history_steps = s.history_steps.clamp(5, 1000);
        s.grid_size = s.grid_size.max(2);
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
        self.recent.truncate(12);
    }
}
