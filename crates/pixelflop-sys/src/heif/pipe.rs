//! Ein installiertes Hilfsprogramm, das nach PNG umwandelt

use super::{Fail, Got};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Eigener Ordner für eine Umwandlung, der danach verschwindet.
struct Room(PathBuf);
impl Room {
    fn new() -> std::io::Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!("pixelflop-heif-{}-{}", std::process::id(), N.fetch_add(1, Relaxed)));
        std::fs::DirBuilder::new().mode(0o700).create(&p)?;
        Ok(Self(p))
    }
}
impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Breite und Höhe aus dem Kopf eines PNG.
fn png_size(d: &[u8]) -> Option<(u32, u32)> {
    let n = |a: usize| Some(u32::from_be_bytes(d.get(a..a + 4)?.try_into().ok()?));
    d.starts_with(b"\x89PNG").then(|| n(16).zip(n(20)))?
}
/// Größte Bildfläche, die in der Datei genannt ist.
fn largest(d: &[u8]) -> u64 {
    d.windows(16).take(1 << 16).filter(|w| &w[..4] == b"ispe").map(|w| u64::from(u32::from_be_bytes([w[8], w[9], w[10], w[11]])) * u64::from(u32::from_be_bytes([w[12], w[13], w[14], w[15]]))).max().unwrap_or(0)
}
/// `None`, wenn es das Programm nicht gibt.
fn run(name: &str, args: &[&Path], dir: &Path) -> Option<Vec<u8>> {
    let o = Command::new(name).args(args).current_dir(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().ok()?;
    let _ = o;
    // Bei mehreren Bildern zählt das Programm sie durch.
    Some(["out.png", "out-1.png"].iter().find_map(|n| std::fs::read(dir.join(n)).ok()).unwrap_or_default())
}
pub fn read(d: &[u8]) -> Result<Got, Fail> {
    let room = Room::new().map_err(|_| Fail::Damaged)?;
    let (a, b) = (room.0.join("in.heic"), room.0.join("out.png"));
    std::fs::write(&a, d).map_err(|_| Fail::Damaged)?;
    let mut there = false;
    for n in ["heif-dec", "heif-convert"] {
        if let Some(v) = run(n, &[&a, &b], &room.0) {
            if !v.is_empty() {
                return Ok(Got::Png(v));
            }
            there = true;
        }
    }
    // Ältere Fassungen von ffmpeg liefern bei Handyfotos nur eine Kachel; die zählt nicht.
    let args = ["-v", "error", "-y", "-i"].map(Path::new);
    if let Some(v) = run("ffmpeg", &[&args[..], &[&a, Path::new("-frames:v"), Path::new("1"), &b]].concat(), &room.0)
        && png_size(&v).is_some_and(|(w, h)| u64::from(w) * u64::from(h) >= largest(d))
    {
        return Ok(Got::Png(v));
    }
    Err(if there { Fail::Damaged } else { Fail::Missing })
}
pub fn can_write() -> bool {
    false
}
pub fn write(_: u32, _: u32, _: &[u8], _: Option<&[u8]>, _: f64, _: &[u8], _: u8) -> Result<Vec<u8>, Fail> {
    Err(Fail::Missing)
}
