//! HEIC, HEIF und AVIF mit dem, was das System mitbringt. Wie bei Videos liefert PixelFlop selbst keine lizenzpflichtigen
//! Verfahren aus: Auf dem Mac arbeitet ImageIO, unter Windows die Bilderweiterungen aus dem Store, sonst ein installiertes
//! `heif-dec`, `heif-convert` oder `ffmpeg`.

#[cfg(target_os = "macos")]
#[path = "heif/mac.rs"]
mod os;
#[cfg(target_os = "windows")]
#[path = "heif/win.rs"]
mod os;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[path = "heif/pipe.rs"]
mod os;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// Dem System fehlt, was dieses Format liest.
    Missing,
    Damaged,
}
/// RGBA ohne vormultiplizierte Deckkraft
pub enum Px {
    Eight(Vec<u8>),
    Sixteen(Vec<u16>),
}
pub enum Got {
    Pixels {
        w: u32,
        h: u32,
        px: Px,
        icc: Option<Vec<u8>>,
        /// Ist das Bild schon so gedreht, wie die Datei es will?
        upright: bool,
    },
    /// Ausgabe eines Hilfsprogramms, aufrecht
    Png(Vec<u8>),
}

pub fn read(d: &[u8]) -> Result<Got, Fail> {
    os::read(d)
}
/// Ob das System HEIC schreiben kann.
pub fn can_write() -> bool {
    os::can_write()
}
/// Schreibt RGBA mit 8 Bit als HEIC, `quality` von 0 bis 1. Angaben kommen aus dem Bild `like`.
pub fn write(w: u32, h: u32, rgba: &[u8], icc: Option<&[u8]>, quality: f64, like: &[u8]) -> Result<Vec<u8>, Fail> {
    if w == 0 || h == 0 || rgba.len() != w as usize * h as usize * 4 {
        return Err(Fail::Damaged);
    }
    os::write(w, h, rgba, icc, quality, like, 1)
}
/// Nur zum Prüfen: ein Bild, das nach EXIF-Zählung `turn` gedreht gezeigt werden soll.
#[doc(hidden)]
pub fn write_turned(w: u32, h: u32, rgba: &[u8], turn: u8) -> Result<Vec<u8>, Fail> {
    os::write(w, h, rgba, None, 0.95, &[], turn)
}
