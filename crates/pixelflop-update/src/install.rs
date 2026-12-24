//! Installation je Betriebssystem.
//!
//! Ein laufendes Programm kann sich nicht zuverlässig selbst ersetzen. Deshalb übernimmt ein kleiner Helfer,
//! sobald die App beendet ist. Pfade gehen als Argumente an die Skripte und werden nie als Befehl ausgewertet.

use crate::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, PartialEq)]
pub enum InstallKind {
    /// Pfad zum App-Paket, etwa `/Applications/PixelFlop.app`.
    MacApp(PathBuf),
    Windows,
    AppImage(PathBuf),
    Deb,
    /// Entwicklungsstand, portable Kopie oder fehlende Schreibrechte: nur Hinweis mit Link.
    Manual,
}

impl InstallKind {
    /// Endung des passenden Pakets am Release.
    pub fn suffix(&self) -> Option<&'static str> {
        match self {
            InstallKind::MacApp(_) => Some("-macos-universal.dmg"),
            InstallKind::Windows => Some("-windows-x64-setup.exe"),
            InstallKind::AppImage(_) => Some("-linux-x86_64.AppImage"),
            InstallKind::Deb => Some("_amd64.deb"),
            InstallKind::Manual => None,
        }
    }
}

/// Prüft durch Anlegen einer Datei, ob ein Ordner beschreibbar ist.
fn writable(dir: &Path) -> bool {
    let p = dir.join(format!(".pixelflop-{}", std::process::id()));
    let ok = std::fs::File::create(&p).is_ok();
    let _ = std::fs::remove_file(p);
    ok
}

/// Erkennt, wie die laufende App installiert wurde.
pub fn detect() -> InstallKind {
    let Ok(exe) = std::env::current_exe() else { return InstallKind::Manual };
    if cfg!(target_os = "macos") {
        let app = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"));
        if let Some(app) = app {
            // Vom DMG gestartet oder von macOS an einen zufälligen Ort verschoben.
            let odd = app.starts_with("/Volumes") || app.components().any(|c| c.as_os_str() == "AppTranslocation");
            if !odd && app.parent().is_some_and(writable) {
                return InstallKind::MacApp(app.to_path_buf());
            }
        }
    } else if cfg!(windows) {
        if exe.parent().is_some_and(|d| d.join("unins000.exe").exists()) {
            return InstallKind::Windows;
        }
    } else if cfg!(target_os = "linux") && cfg!(target_arch = "x86_64") {
        if let Some(a) = std::env::var_os("APPIMAGE").map(PathBuf::from) {
            if a.is_file() && a.parent().is_some_and(writable) {
                return InstallKind::AppImage(a);
            }
        }
        if exe == Path::new("/usr/bin/pixelflop") && Path::new("/usr/bin/pkexec").exists() && Path::new("/usr/bin/apt-get").exists() {
            return InstallKind::Deb;
        }
    }
    InstallKind::Manual
}

const WAIT: &str = r#"
i=0
while kill -0 "$pid" 2>/dev/null; do
  i=$((i+1))
  # Läuft die App nach zwei Minuten noch, wird nichts verändert.
  [ "$i" -gt 600 ] && exit 1
  sleep 0.2
done
"#;

const MAC: &str = r#"
finish() { printf '%s\n' "$1" > "$status"; rm -f "$pkg"; open "$target"; exit 0; }
mnt=$(mktemp -d) || finish failed
hdiutil attach -nobrowse -readonly -noautoopen -mountpoint "$mnt" "$pkg" >/dev/null 2>&1 || finish failed
new="$target.new"; old="$target.old"
rm -rf "$new" "$old"
ok=1
ditto "$mnt/PixelFlop.app" "$new" && codesign --verify --deep --strict "$new" || ok=0
hdiutil detach "$mnt" >/dev/null 2>&1 || hdiutil detach -force "$mnt" >/dev/null 2>&1
rmdir "$mnt" 2>/dev/null
if [ "$ok" = 0 ]; then rm -rf "$new"; finish failed; fi
if ! mv "$target" "$old"; then rm -rf "$new"; finish failed; fi
if ! mv "$new" "$target"; then mv "$old" "$target"; rm -rf "$new"; finish failed; fi
rm -rf "$old"
finish ok
"#;

const APPIMAGE: &str = r#"
r=failed
chmod +x "$pkg" && cp "$pkg" "$target.new" && chmod +x "$target.new" && mv -f "$target.new" "$target" && r=ok
rm -f "$target.new" "$pkg"
printf '%s\n' "$r" > "$status"
exec "$target"
"#;

const DEB: &str = r#"
r=failed
pkexec /usr/bin/apt-get install -y "$pkg" && r=ok
rm -f "$pkg"
printf '%s\n' "$r" > "$status"
exec /usr/bin/pixelflop
"#;

fn script(body: &str) -> String {
    format!("pid=$1\npkg=$2\ntarget=$3\nstatus=$4\n{WAIT}{body}")
}

fn status_file(dir: &Path) -> PathBuf {
    dir.join("update-status")
}

fn shell(body: &str, pid: u32, pkg: &Path, target: &Path, dir: &Path) -> Command {
    let mut c = Command::new("/bin/sh");
    c.arg("-c").arg(script(body)).arg("pixelflop-update").arg(pid.to_string()).arg(pkg).arg(target).arg(status_file(dir));
    c
}

/// Startet den Helfer. Danach muss sich die App zeitnah beenden.
pub fn launch_installer(kind: &InstallKind, pkg: &Path, dir: &Path) -> Result<(), Error> {
    let pid = std::process::id();
    let _ = std::fs::remove_file(status_file(dir));
    let mut c = match kind {
        InstallKind::MacApp(app) => shell(MAC, pid, pkg, app, dir),
        InstallKind::AppImage(a) => shell(APPIMAGE, pid, pkg, a, dir),
        InstallKind::Deb => shell(DEB, pid, pkg, Path::new("/usr/bin/pixelflop"), dir),
        InstallKind::Windows => {
            // Das Installationsprogramm wartet selbst auf das Ende der App und startet sie danach.
            let mut c = Command::new(pkg);
            c.args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]).arg(format!("/WAITPID={pid}"));
            c
        }
        InstallKind::Manual => return Err(Error::Unsupported),
    };
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Eigene Prozessgruppe, damit der Helfer das Ende der App überlebt.
        c.process_group(0);
    }
    if let InstallKind::AppImage(_) = kind {
        // Umgebung des alten AppImages nicht an das neue vererben.
        for k in ["APPDIR", "APPIMAGE", "ARGV0", "LD_LIBRARY_PATH", "OWD"] {
            c.env_remove(k);
        }
    }
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).current_dir(std::env::temp_dir()).spawn()?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Installed,
    Failed,
}
/// Ergebnis des letzten Updates; wird beim ersten Start danach einmal gemeldet.
pub fn take_outcome(dir: &Path) -> Option<Outcome> {
    let p = status_file(dir);
    let s = std::fs::read_to_string(&p).ok()?;
    let _ = std::fs::remove_file(p);
    Some(if s.trim() == "ok" { Outcome::Installed } else { Outcome::Failed })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn appimage_is_replaced_after_exit_and_restarted() {
        let d = tempfile::tempdir().unwrap();
        // Leerzeichen und Sonderzeichen im Pfad dürfen nicht stören.
        let dir = d.path().join("mein $(touch böse) ordner");
        std::fs::create_dir_all(&dir).unwrap();
        let (pkg, target) = (dir.join("neu.AppImage"), dir.join("Pixel Flop.AppImage"));
        std::fs::write(&pkg, "#!/bin/sh\necho gestartet > \"$(dirname \"$0\")/lief\"\n").unwrap();
        std::fs::write(&target, "alt").unwrap();
        let mut app = Command::new("sleep").arg("0.6").spawn().unwrap();
        let mut h = shell(APPIMAGE, app.id(), &pkg, &target, &dir).current_dir(&dir).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(250));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "alt", "wartet auf das Ende der App");
        app.wait().unwrap();
        assert!(h.wait().unwrap().success());
        assert_eq!(std::fs::read_to_string(dir.join("lief")).unwrap().trim(), "gestartet");
        assert_eq!(take_outcome(&dir), Some(Outcome::Installed));
        assert_eq!(take_outcome(&dir), None);
        assert!(!pkg.exists() && !dir.join("böse").exists());
    }

    #[test]
    fn scripts_are_valid_shell() {
        for b in [MAC, APPIMAGE, DEB] {
            assert!(Command::new("/bin/sh").args(["-n", "-c", &script(b)]).status().unwrap().success());
        }
    }
}
