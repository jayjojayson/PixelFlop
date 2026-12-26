//! Spielt eine WAV-Datei ab, mit dem, was jedes System dafür mitbringt.

use std::path::Path;

/// Klingt, bis die Datei zu Ende ist oder der Wert verschwindet.
#[cfg(not(target_os = "windows"))]
pub struct Playing(std::process::Child);
#[cfg(not(target_os = "windows"))]
pub fn play(p: &Path) -> Option<Playing> {
    use std::process::{Command, Stdio};
    let tools: &[&str] = if cfg!(target_os = "macos") { &["afplay"] } else { &["pw-play", "paplay", "aplay"] };
    tools.iter().find_map(|t| Command::new(t).arg(p).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()).map(Playing)
}
#[cfg(not(target_os = "windows"))]
impl Drop for Playing {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(target_os = "windows")]
pub struct Playing(());
#[cfg(target_os = "windows")]
pub fn play(p: &Path) -> Option<Playing> {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
    // SAFETY: Der Name lebt bis nach dem Aufruf; danach hat das System die Datei geöffnet.
    unsafe { PlaySoundW(&windows::core::HSTRING::from(p.as_os_str()), None, SND_FILENAME | SND_ASYNC | SND_NODEFAULT) }.as_bool().then_some(Playing(()))
}
#[cfg(target_os = "windows")]
impl Drop for Playing {
    fn drop(&mut self) {
        // SAFETY: Ohne Namen hält der Aufruf nur den laufenden Ton an.
        unsafe {
            let _ = windows::Win32::Media::Audio::PlaySoundW(windows::core::PCWSTR::null(), None, Default::default());
        }
    }
}
