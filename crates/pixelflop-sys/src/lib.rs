//! Was nur das Betriebssystem weiß: Papierkorb, Farbprofil des Monitors, Dateien aus dem Finder, Menüleiste und Trackpad auf dem Mac,
//! Druck und Lage des Stifts auf Mac und Windows, Farben von irgendwo auf dem Bildschirm.
//!
//! Auf Systemen ohne die jeweilige Funktion tun die Aufrufe nichts.

pub mod bin;
pub mod clock;
pub mod heif;
pub mod pick;
pub mod sound;
pub mod swap;
pub mod video;

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
use mac as os;
#[cfg(target_os = "windows")]
mod win;
#[cfg(target_os = "windows")]
use win as os;
#[cfg(all(unix, not(target_os = "macos")))]
mod x11;
#[cfg(all(unix, not(target_os = "macos")))]
use x11 as os;

/// Eintrag der Menüleiste.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Menu { name: String, on: bool, items: Vec<Item> },
    Entry { name: String, on: bool, mark: bool, key: Option<Keys>, id: u32 },
    Line,
}
/// Tastenkürzel, das neben einem Eintrag steht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    pub key: char,
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}
/// Texte und Nummern im Menü mit dem Programmnamen.
#[derive(Clone, Debug, PartialEq)]
pub struct Home {
    pub about: (String, u32),
    pub prefs: (String, u32),
    pub hide: String,
    pub others: String,
    pub all: String,
    pub quit: (String, u32),
}

static FILES: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);
static PICKS: Mutex<Vec<u32>> = Mutex::new(vec![]);
static WAKE: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);
static PEN: Mutex<Option<Pen>> = Mutex::new(None);
static TAPPED: AtomicBool = AtomicBool::new(false);

/// Ein aufliegender Stift.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pen {
    /// Druck von 0 bis 1.
    pub pressure: f32,
    /// Neigung nach rechts und nach unten, je -1 bis 1.
    pub tilt: [f32; 2],
    /// Drehung um die eigene Achse im Bogenmaß.
    pub turn: f32,
}
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
fn set_pen(p: Option<Pen>) {
    if let Ok(mut l) = PEN.lock() {
        *l = p;
    }
}

fn wake() {
    if let Ok(w) = WAKE.lock()
        && let Some(w) = &*w
    {
        w();
    }
}

/// Vor dem Öffnen des Fensters aufrufen. Danach kommen Dateien aus dem Finder und der Druck des Stifts an.
pub fn listen() {
    os::listen();
}
/// Wird gerufen, sobald `files`, `picks` oder `pick::take` etwas liefern.
pub fn on_event(f: impl Fn() + Send + 'static) {
    if let Ok(mut w) = WAKE.lock() {
        *w = Some(Box::new(f));
    }
}
/// Dateien, die das System seit dem letzten Aufruf zum Öffnen geschickt hat.
pub fn files() -> Vec<PathBuf> {
    FILES.lock().map(|mut f| std::mem::take(&mut *f)).unwrap_or_default()
}
/// Nummern der seit dem letzten Aufruf gewählten Menüpunkte.
pub fn picks() -> Vec<u32> {
    PICKS.lock().map(|mut f| std::mem::take(&mut *f)).unwrap_or_default()
}
/// Druck und Lage des Stifts, solange einer aufliegt.
pub fn pen() -> Option<Pen> {
    PEN.lock().ok().and_then(|p| *p)
}
/// Wurde das Trackpad seit dem letzten Aufruf mit zwei Fingern doppelt angetippt?
pub fn tapped() -> bool {
    TAPPED.swap(false, Relaxed)
}
/// Gibt es außerhalb des Fensters eine Menüleiste?
pub const HAS_MENU: bool = cfg!(target_os = "macos");
/// Rechnet das System Farben selbst in das Profil des Monitors um?
pub const MATCHES_COLORS: bool = cfg!(target_os = "macos");

/// Setzt die Menüleiste neu. Nur vom Hauptfaden aus wirksam.
pub fn set_menu(home: &Home, menus: &[Item]) {
    os::set_menu(home, menus);
}
/// ICC-Profil des Monitors, auf dem das Fenster liegt.
pub fn screen_profile() -> Option<Vec<u8>> {
    os::screen_profile()
}

#[cfg(test)]
mod tests {
    #[test]
    fn nothing_waits_at_first() {
        assert!(super::files().is_empty() && super::picks().is_empty() && super::pen().is_none());
        super::on_event(|| {});
        super::wake();
    }
    #[test]
    fn a_profile_carries_its_signature() {
        // Ohne Bildschirm gibt es keins, mit Bildschirm muss es ein echtes sein.
        if let Some(p) = super::screen_profile() {
            assert_eq!(&p[36..40], b"acsp");
        }
    }
}
