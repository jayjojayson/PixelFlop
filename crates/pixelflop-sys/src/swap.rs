//! Große Speicherbereiche, die auf der Festplatte liegen statt im Arbeitsspeicher.
//!
//! Das Betriebssystem hält nur die gerade benutzten Seiten vor und schreibt den Rest in eine namenlose Datei.
//! Die verschwindet mit dem Bereich, auch wenn das Programm abstürzt.

use memmap2::MmapMut;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Schreibbarer, mit Nullen gefüllter Bereich in einer Datei, die nur dieses Programm kennt.
pub struct Map(MmapMut);

impl Map {
    /// Schlägt fehl, wenn der Platz auf der Festplatte nicht reicht.
    pub fn new(dir: &Path, bytes: usize) -> io::Result<Map> {
        let f = nameless(dir)?;
        reserve(&f, bytes as u64)?;
        // SAFETY: Die Datei hat keinen Namen mehr oder ist für andere gesperrt, niemand sonst kann sie ändern oder kürzen.
        // Ihr Platz ist reserviert, Schreiben kann also nicht an einer vollen Festplatte scheitern.
        Ok(Map(unsafe { MmapMut::map_mut(&f)? }))
    }
}
impl std::ops::Deref for Map {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0
    }
}
impl std::ops::DerefMut for Map {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}

/// Eine Datei, die mit dem letzten Zugriff von selbst verschwindet.
pub fn nameless(dir: &Path) -> io::Result<File> {
    static N: AtomicU64 = AtomicU64::new(0);
    let p = dir.join(format!("pixelflop-{}-{}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let mut o = OpenOptions::new();
    o.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_DELETE_ON_CLOSE, FILE_ATTRIBUTE_TEMPORARY; für andere Programme gesperrt
        o.custom_flags(0x0400_0000).attributes(0x100).share_mode(0);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let f = o.open(&p)?;
    #[cfg(unix)]
    std::fs::remove_file(&p)?;
    Ok(f)
}

/// Belegt den Platz wirklich, damit spätere Schreibzugriffe nicht ins Leere gehen.
fn reserve(f: &File, n: u64) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::os::fd::AsRawFd;
        let len = i64::try_from(n).map_err(io::Error::other)?;
        let mut s = libc::fstore_t { fst_flags: libc::F_ALLOCATEALL, fst_posmode: libc::F_PEOFPOSMODE, fst_offset: 0, fst_length: len, fst_bytesalloc: 0 };
        // SAFETY: gültiger Dateizeiger und eine vollständig ausgefüllte Beschreibung auf dem Stapel.
        if unsafe { libc::fcntl(f.as_raw_fd(), libc::F_PREALLOCATE, &raw mut s) } == -1 {
            return Err(io::Error::last_os_error());
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        let len = i64::try_from(n).map_err(io::Error::other)?;
        // SAFETY: gültiger Dateizeiger, keine weiteren Zeiger beteiligt.
        let e = unsafe { libc::posix_fallocate64(f.as_raw_fd(), 0, len) };
        if e != 0 {
            return Err(io::Error::from_raw_os_error(e));
        }
    }
    f.set_len(n)
}

/// Eingebauter Arbeitsspeicher in Bytes.
pub fn memory() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        let (mut v, mut n) = (0u64, size_of::<u64>());
        // SAFETY: Name endet mit Null, Ziel und Länge passen zusammen.
        let e = unsafe { libc::sysctlbyname(c"hw.memsize".as_ptr(), (&raw mut v).cast(), &raw mut n, std::ptr::null_mut(), 0) };
        (e == 0 && v > 0).then_some(v)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // SAFETY: reine Abfragen ohne Zeiger.
        let (n, s) = unsafe { (libc::sysconf(libc::_SC_PHYS_PAGES), libc::sysconf(libc::_SC_PAGESIZE)) };
        (n > 0 && s > 0).then(|| n as u64 * s as u64)
    }
    #[cfg(windows)]
    {
        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        // SAFETY: Struktur mit richtig gesetzter Länge auf dem Stapel.
        unsafe { GlobalMemoryStatusEx(&raw mut m) }.ok()?;
        Some(m.ullTotalPhys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_map_starts_empty_and_keeps_what_is_written() {
        let d = std::env::temp_dir().join(format!("pixelflop-map-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut m = Map::new(&d, 3 << 20).unwrap();
        assert!(m.len() == 3 << 20 && m.iter().all(|v| *v == 0));
        m[2 << 20] = 7;
        assert_eq!(m[2 << 20], 7);
        #[cfg(unix)]
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        drop(m);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        // So viel Platz hat niemand: lieber ein Fehler als ein Absturz beim Schreiben.
        assert!(Map::new(&d, 1 << 60).is_err());
        assert!(memory().unwrap() > 256 << 20);
    }
}
