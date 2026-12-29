//! Dateiformate.

pub mod avi;
pub mod book;
pub mod exr;
pub mod fits;
pub mod flat;
mod fx;
pub mod heif;
pub mod kra;
pub mod ora;
pub mod pdf;
pub mod pdfin;
pub mod pdn;
mod plain;
pub mod presets;
pub mod project;
pub mod psd;
pub mod raw;
pub mod tiff;
pub mod xcf;
pub mod zip;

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
    /// Unsere Endung, aber der Inhalt stammt von einem anderen Programm.
    Foreign,
    /// Dem System fehlt, was HEIC und AVIF liest.
    NoHeif,
}
impl Error {
    pub fn message(&self, de: bool) -> String {
        match (self, de) {
            (Error::Io(e), true) => format!("Dateifehler: {e}"),
            (Error::Io(e), false) => format!("File error: {e}"),
            (Error::NewerVersion, true) => "Die Datei stammt aus einer neueren Version von PixelFlop.".into(),
            (Error::NewerVersion, false) => "This file was made with a newer version of PixelFlop.".into(),
            (Error::Damaged(w), true) => format!("Die Datei ist beschädigt oder unvollständig ({w})."),
            (Error::Damaged(w), false) => format!("The file is damaged or incomplete ({}).", english(w)),
            (Error::Unsupported(w), true) => format!("Nicht unterstützt: {w}"),
            (Error::Unsupported(w), false) => format!("Not supported: {}", english(w)),
            (Error::NoHeif, de) => {
                let (d, e) = if cfg!(target_os = "windows") { NO_HEIF[0] } else { NO_HEIF[1] };
                if de { d } else { e }.into()
            }
            (Error::Foreign, true) => FOREIGN.0.into(),
            (Error::Foreign, false) => FOREIGN.1.into(),
            (Error::TooLarge, true) => "Das Bild ist zu groß.".into(),
            (Error::TooLarge, false) => "The image is too large.".into(),
        }
    }
}
pub const FOREIGN: (&str, &str) = (
    "Das ist keine Datei von PixelFlop. Andere Programme nutzen dieselbe Endung, vermutlich gehört sie zu einem davon.",
    "This is not a PixelFlop file. Other programs use the same extension, so it probably belongs to one of them.",
);
/// Was für HEIC fehlt, unter Windows und unter Linux (deutsch, englisch).
pub const NO_HEIF: [(&str, &str); 2] = [
    (
        "Für diese Datei braucht Windows die „HEIF-Bilderweiterungen“ aus dem Microsoft Store, für HEIC zusätzlich die „HEVC-Videoerweiterungen“.",
        "Windows needs the “HEIF Image Extensions” from the Microsoft Store for this file, and for HEIC the “HEVC Video Extensions” as well.",
    ),
    ("Für diese Datei fehlt das Programm heif-dec. Es steckt im Paket libheif-examples, libheif-tools oder libheif.", "This file needs the program heif-dec. It comes with the package libheif-examples, libheif-tools or libheif."),
];
/// Welche Stelle einer Datei gemeint ist (deutsch, englisch).
pub const PLACES: &[(&str, &str)] = &[
    ("Bilddaten", "image data"),
    ("Vorgaben", "presets"),
    ("Kopf", "header"),
    ("Daten", "data"),
    ("Verlauf", "history"),
    ("Farbprofil", "color profile"),
    ("Auswahl", "selection"),
    ("Ebenen", "layers"),
    ("Krita-Ebene", "Krita layer"),
    ("ZIP-Eintrag", "ZIP entry"),
    ("PDN 1 und 2", "PDN 1 and 2"),
    ("TIFF mit Ebenen in diesem Farbmodus", "TIFF with layers in this color mode"),
    ("AVI über 4 GB", "AVI beyond 4 GB"),
    ("PDF mit Kennwort", "PDF with a password"),
    ("PSD mit mehr als 56 Kanälen", "PSD with more than 56 channels"),
    ("PSD über 30.000 Pixel Kantenlänge, größere Bilder gehen als PSB", "PSD beyond 30,000 pixels per side, larger images can be saved as PSB"),
];
fn english(w: &str) -> &str {
    PLACES.iter().find(|p| p.0 == w).map_or(w, |p| p.1)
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

/// Endung des eigenen Formats für Bilder.
pub const OWN: &str = "pfp";
/// So hieß sie bis 0.3.4. Diese Dateien öffnen sich weiter und behalten beim Speichern ihren Namen.
pub const OWN_OLD: &str = "pixelflop";
/// Alte und neue Endung der Modelle, für beide Bereiche an einer Stelle.
pub const OWN_3D: [&str; 2] = ["pf3d", "pixelflop3d"];
/// Heutige Schreibweise einer Endung.
pub fn current(ext: &str) -> &str {
    match ext {
        OWN_OLD => OWN,
        e if e == OWN_3D[1] => OWN_3D[0],
        e => e,
    }
}
pub fn is_own(p: &Path) -> bool {
    current(&extension(p)) == OWN
}
/// Endung, nach der eine Datei zu behandeln ist. Bei unseren eigenen entscheidet der Inhalt: Die kurzen nutzen auch andere
/// Programme, und ein Bild kann versehentlich die Endung eines Modells tragen.
pub fn kind(p: &Path) -> String {
    let ext = extension(p);
    let now = current(&ext);
    if now != OWN && now != OWN_3D[0] {
        return ext;
    }
    let mut head = vec![];
    _ = std::fs::File::open(p).and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, 80), &mut head));
    if head.starts_with(project::MAGIC) {
        OWN.into()
    } else if head.starts_with(b"PK") && head.windows(MODEL.len()).any(|w| w == MODEL) {
        OWN_3D[0].into()
    } else {
        now.into()
    }
}
/// Kennung am Anfang jedes Modells.
const MODEL: &[u8] = b"application/x-pixelflop-3d";

pub const OPEN_EXT: &[&str] = &[
    OWN, OWN_OLD, "psd", "psb", "ora", "kra", "xcf", "pdn", "png", "jpg", "jpeg", "jfif", "webp", "tif", "tiff", "bmp", "gif", "ico", "tga", "qoi", "pnm", "pbm", "pgm",
    "ppm", "heic", "heif", "hif", "avif", "hdr", "exr", "dds", "ff", "fits", "fit", "fts", "svg", "pdf", "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "raf", "rw2", "orf", "ori", "pef", "srw", "raw", "rwl", "3fr", "fff", "iiq", "erf",
    "mef", "mos", "mrw", "dcr", "dcs", "kdc", "x3f", "ari", "crm",
];

pub struct Opened {
    pub doc: Document,
    /// Hinweise auf Inhalte, die nicht vollständig übernommen wurden.
    pub notes: Vec<Note>,
}
impl Note {
    pub const ALL: [Note; 10] = [
        Note::TextAsPixels,
        Note::AdjustmentsSkipped,
        Note::DuotoneAsGray,
        Note::EffectsSkipped,
        Note::AdjustmentsNotSaved,
        Note::StylesBaked,
        Note::ShapesAsPixels,
        Note::Merged,
        Note::BlendChanged,
        Note::LayersSkipped,
    ];
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    TextAsPixels,
    AdjustmentsSkipped,
    DuotoneAsGray,
    EffectsSkipped,
    AdjustmentsNotSaved,
    StylesBaked,
    ShapesAsPixels,
    Merged,
    BlendChanged,
    LayersSkipped,
}
impl Note {
    pub fn text(self, de: bool) -> &'static str {
        let (d, e) = match self {
            Note::TextAsPixels => ("Text und Formen wurden als Pixel übernommen.", "Text and shapes were imported as pixels."),
            Note::StylesBaked => ("Ebenenstile sind fest in die Pixel eingerechnet.", "Layer styles are baked into the pixels."),
            Note::ShapesAsPixels => ("Text, Formen und Smartobjekte sind als Pixel gespeichert.", "Text, shapes and smart objects are saved as pixels."),
            Note::Merged => ("Gruppen mit Maske oder Stil sind zu einer Ebene zusammengefasst.", "Groups with a mask or style are merged into one layer."),
            Note::BlendChanged => ("Einige Mischmodi gibt es auf der anderen Seite nicht genau so.", "Some blend modes have no exact match."),
            Note::LayersSkipped => ("Einige Ebenen (etwa Vektor-, Filter- oder verknüpfte Ebenen) wurden nicht übernommen.", "Some layers (such as vector, filter or linked layers) were not imported."),
            Note::AdjustmentsSkipped => ("Einige Einstellungsebenen aus der PSD wurden nicht übernommen.", "Some adjustment layers in the PSD were not imported."),
            Note::DuotoneAsGray => ("PSD-Dateien geben Duplex nur als Graustufen weiter, ohne die Druckfarben.", "PSD files pass duotones on as grayscale only, without the inks."),
            Note::EffectsSkipped => ("Einige Ebenenstile aus der PSD wurden nicht übernommen.", "Some layer styles in the PSD were not imported."),
            Note::AdjustmentsNotSaved => ("Einstellungsebenen sind nur im Gesamtbild enthalten.", "Adjustment layers are only in the merged image."),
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
    if data.starts_with(xcf::MAGIC) {
        return xcf::decode(data, name);
    }
    if data.starts_with(pdn::MAGIC) {
        return pdn::decode(data);
    }
    if data.starts_with(fits::MAGIC) {
        return fits::decode(data, name);
    }
    if data.starts_with(b"%PDF") {
        let b = pdfin::Book::open(data)?;
        let all: Vec<usize> = (0..b.len().min(100)).collect();
        return Ok(Opened { doc: pdfin::document(&b, &all, 200.0, true, name)?, notes: vec![] });
    }
    if data.starts_with(b"PK\x03\x04") {
        let z = zip::Archive::open(data)?;
        return match z.get("mimetype").as_deref().map(<[u8]>::trim_ascii) {
            Some(ora::MIME) => ora::decode(&z, name),
            Some(kra::MIME | b"application/x-kra") => kra::decode(&z, name),
            _ => Err(Error::Unsupported("ZIP".into())),
        };
    }
    if let Some(o) = data.starts_with(exr::MAGIC).then(|| exr::decode(data)).flatten() {
        return o;
    }
    if ext == "svg" || data.starts_with(b"<svg") || data.starts_with(b"<?xml") {
        return Ok(Opened { doc: flat::open_svg(data, name)?, notes: vec![] });
    }
    if raw::is_raw(data, ext) {
        let p = raw::decode(data)?;
        return Ok(Opened { doc: raw::document(&p, &raw::start_values(&p).into(), name)?, notes: vec![] });
    }
    flat::open(data, ext, name).map_err(|e| if current(ext) == OWN { Error::Foreign } else { e })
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
