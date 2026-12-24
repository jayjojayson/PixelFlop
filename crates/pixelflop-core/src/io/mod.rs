//! Dateiformate.

pub mod flat;
pub mod project;
pub mod psd;

use crate::document::Document;
use std::io::Write;
use std::path::Path;

/// Verständliche Fehler, die die Oberfläche direkt anzeigen kann (deutsch, englisch).
#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    NewerVersion,
    Damaged(&'static str),
    Unsupported(String),
    TooLarge,
}
impl Error {
    pub fn message(&self, de: bool) -> String {
        match (self, de) {
            (Error::Io(e), true) => format!("Dateifehler: {e}"),
            (Error::Io(e), false) => format!("File error: {e}"),
            (Error::NewerVersion, true) => "Die Datei stammt aus einer neueren Version von PixelFlop.".into(),
            (Error::NewerVersion, false) => "This file was made with a newer version of PixelFlop.".into(),
            (Error::Damaged(w), true) => format!("Die Datei ist beschädigt oder unvollständig ({w})."),
            (Error::Damaged(w), false) => format!("The file is damaged or incomplete ({w})."),
            (Error::Unsupported(w), true) => format!("Nicht unterstützt: {w}"),
            (Error::Unsupported(w), false) => format!("Not supported: {w}"),
            (Error::TooLarge, true) => "Das Bild ist zu groß.".into(),
            (Error::TooLarge, false) => "The image is too large.".into(),
        }
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message(false))
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
pub type Result<T> = std::result::Result<T, Error>;

pub const OPEN_EXT: &[&str] = &[
    "pixelflop", "psd", "psb", "png", "jpg", "jpeg", "jfif", "webp", "tif", "tiff", "bmp", "gif", "ico", "tga", "qoi", "pnm", "pbm", "pgm",
    "ppm", "hdr", "exr", "dds", "ff", "svg",
];

pub struct Opened {
    pub doc: Document,
    /// Hinweise auf Inhalte, die nicht vollständig übernommen wurden.
    pub notes: Vec<Note>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    TextAsPixels,
    AdjustmentsSkipped,
    ReducedTo8Bit,
    CmykConverted,
    EffectsSkipped,
    StylesNotSaved,
    AdjustmentsNotSaved,
}
impl Note {
    pub fn text(self, de: bool) -> &'static str {
        let (d, e) = match self {
            Note::TextAsPixels => ("Text und Formen wurden als Pixel übernommen.", "Text and shapes were imported as pixels."),
            Note::AdjustmentsSkipped => ("Einstellungsebenen aus der PSD wurden nicht übernommen.", "Adjustment layers in the PSD were not imported."),
            Note::ReducedTo8Bit => ("Das Bild wurde auf 8 Bit je Kanal reduziert.", "The image was reduced to 8 bits per channel."),
            Note::CmykConverted => ("CMYK wurde ohne Farbprofil nach RGB umgerechnet, Farben können abweichen.", "CMYK was converted to RGB without a profile; colors may differ."),
            Note::EffectsSkipped => ("Ebenenstile aus der PSD wurden nicht übernommen.", "Layer styles in the PSD were not imported."),
            Note::StylesNotSaved => ("Ebenenstile sind in der PSD nur im Gesamtbild enthalten, nicht je Ebene.", "Layer styles are only in the PSD's merged image, not per layer."),
            Note::AdjustmentsNotSaved => ("Einstellungsebenen sind in der PSD nur im Gesamtbild enthalten.", "Adjustment layers are only in the PSD's merged image."),
        };
        if de { d } else { e }
    }
}

pub fn extension(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn open(path: &Path) -> Result<Opened> {
    let data = std::fs::read(path)?;
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    open_bytes(&data, &extension(path), &name)
}

/// Erkennt das Format am Inhalt, die Endung ist nur ein Hinweis.
pub fn open_bytes(data: &[u8], ext: &str, name: &str) -> Result<Opened> {
    if data.starts_with(project::MAGIC) {
        return Ok(Opened { doc: project::decode(data)?, notes: vec![] });
    }
    if data.starts_with(b"8BPS") {
        return psd::decode(data, name);
    }
    if ext == "svg" || data.starts_with(b"<svg") || data.starts_with(b"<?xml") {
        return Ok(Opened { doc: flat::open_svg(data, name)?, notes: vec![] });
    }
    flat::open(data, ext, name)
}

/// Schreibt erst daneben und benennt dann um; ein Abbruch beschädigt keine vorhandene Datei.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = std::path::PathBuf::from(tmp);
    let run = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        if let Ok(m) = std::fs::metadata(path) {
            let _ = std::fs::set_permissions(&tmp, m.permissions());
        }
        std::fs::rename(&tmp, path)
    };
    run().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        Error::Io(e)
    })
}
