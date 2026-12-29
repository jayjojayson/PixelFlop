//! Dateien in den Papierkorb legen. Endgültig gelöscht wird hier nie: Geht es nicht, bleibt die Datei liegen.

use std::path::Path;

/// Legt eine Datei in den Papierkorb des Systems.
pub fn trash(p: &Path) -> Result<(), String> {
    let p = std::path::absolute(p).map_err(|e| e.to_string())?;
    if !p.exists() {
        return Err(std::io::Error::from(std::io::ErrorKind::NotFound).to_string());
    }
    go(&p)?;
    // Manche Netzlaufwerke melden Erfolg und tun nichts.
    if p.exists() { Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).to_string()) } else { Ok(()) }
}

#[cfg(target_os = "macos")]
fn go(p: &Path) -> Result<(), String> {
    let s = p.to_str().ok_or("UTF-8")?;
    let url = objc2_foundation::NSURL::fileURLWithPath(&objc2_foundation::NSString::from_str(s));
    objc2_foundation::NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, None).map_err(|e| e.localizedDescription().to_string())
}

#[cfg(target_os = "windows")]
fn go(p: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::Shell::{FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_SILENT, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW};
    use windows::core::PCWSTR;
    // Die Liste endet mit einer zweiten Null.
    let name: Vec<u16> = p.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(name.as_ptr()),
        // Hat ein Laufwerk keinen Papierkorb, fragt Windows selbst nach, statt still zu löschen.
        fFlags: (FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_SILENT.0 | FOF_WANTNUKEWARNING.0) as u16,
        ..Default::default()
    };
    // SAFETY: `op` und der Name darin leben bis nach dem Aufruf.
    let r = unsafe { SHFileOperationW(&mut op) };
    if r == 0 && !op.fAnyOperationsAborted.as_bool() { Ok(()) } else { Err(format!("Windows {r:#x}")) }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn go(p: &Path) -> Result<(), String> {
    let data = std::env::var_os("XDG_DATA_HOME").map(std::path::PathBuf::from).filter(|d| d.is_absolute());
    let data = data.or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share"))).ok_or("HOME")?;
    free::put(p, &data.join("Trash")).map_err(|e| e.to_string())
}

/// Papierkorb nach der Vereinbarung der freien Arbeitsflächen (freedesktop.org).
#[cfg(any(all(unix, not(target_os = "macos")), all(test, unix)))]
mod free {
    use std::fmt::Write as _;
    use std::io::{ErrorKind, Result, Write};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    use std::path::{Path, PathBuf};

    pub fn put(p: &Path, home: &Path) -> Result<()> {
        match into(p, home, p) {
            // Auf anderen Laufwerken liegt der Papierkorb an deren oberster Stelle.
            Err(e) if e.kind() == ErrorKind::CrossesDevices => {
                let top = top(p)?;
                // SAFETY: Die Abfrage hat keine Bedingungen und kann nicht fehlschlagen.
                let user = unsafe { libc::getuid() };
                into(p, &top.join(format!(".Trash-{user}")), p.strip_prefix(&top).unwrap_or(p))
            }
            r => r,
        }
    }
    fn top(p: &Path) -> Result<PathBuf> {
        let dev = std::fs::symlink_metadata(p)?.dev();
        let mut at = p.parent().unwrap_or(p);
        while let Some(up) = at.parent().filter(|u| std::fs::metadata(u).is_ok_and(|m| m.dev() == dev)) {
            at = up;
        }
        Ok(at.into())
    }
    fn into(p: &Path, bin: &Path, note: &Path) -> Result<()> {
        let (files, info) = (bin.join("files"), bin.join("info"));
        for d in [&files, &info] {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(d)?;
        }
        let name = p.file_name().ok_or(ErrorKind::InvalidInput)?;
        for i in 1.. {
            let mut n = name.to_owned();
            if i > 1 {
                n = Path::new(name).file_stem().unwrap_or(name).to_owned();
                n.push(format!(".{i}"));
                if let Some(e) = Path::new(name).extension() {
                    n.push(".");
                    n.push(e);
                }
            }
            let to = files.join(&n);
            n.push(".trashinfo");
            let note_at = info.join(&n);
            // Wer den Zettel anlegt, dem gehört der Name.
            let mut f = match std::fs::OpenOptions::new().write(true).create_new(true).open(&note_at) {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                f => f?,
            };
            let r = if to.exists() { Err(ErrorKind::AlreadyExists.into()) } else { f.write_all(text(note).as_bytes()).and_then(|()| std::fs::rename(p, &to)) };
            if r.is_err() {
                let _ = std::fs::remove_file(&note_at);
            }
            match r {
                Err(e) if e.kind() == ErrorKind::AlreadyExists && i < 10_000 => continue,
                r => return r,
            }
        }
        Ok(())
    }
    fn text(p: &Path) -> String {
        let mut s = String::from("[Trash Info]\nPath=");
        for b in p.as_os_str().as_bytes() {
            if b.is_ascii_alphanumeric() || b"/-_.~".contains(b) { s.push(*b as char) } else { _ = write!(s, "%{b:02X}") }
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) as libc::time_t;
        // SAFETY: Beide Zeiger sind gültig, die Funktion füllt nur `t`.
        let t = unsafe {
            let mut t: libc::tm = std::mem::zeroed();
            libc::localtime_r(&now, &mut t);
            t
        };
        let _ = write!(s, "\nDeletionDate={:04}-{:02}-{:02}T{:02}:{:02}:{:02}\n", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec);
        s
    }

    #[test]
    fn keeps_every_file() {
        let d = std::env::temp_dir().join(format!("pixelflop-bin-{}", std::process::id()));
        std::fs::create_dir_all(d.join("a b")).unwrap();
        let f = d.join("a b/Föto.jpg");
        for i in 1..=3 {
            std::fs::write(&f, [i]).unwrap();
            put(&f, &d.join("Trash")).unwrap();
            assert!(!f.exists());
        }
        for (n, i) in [("Föto.jpg", 1), ("Föto.2.jpg", 2), ("Föto.3.jpg", 3)] {
            assert_eq!(std::fs::read(d.join("Trash/files").join(n)).unwrap(), [i]);
            let t = std::fs::read_to_string(d.join("Trash/info").join(format!("{n}.trashinfo"))).unwrap();
            assert!(t.starts_with("[Trash Info]\nPath=/") && t.contains("/a%20b/F%C3%B6to.jpg\nDeletionDate=20"), "{t}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn missing_files_are_an_error() {
        assert!(super::trash(std::path::Path::new("/gibt/es/nicht.jpg")).is_err());
    }
}
