//! Update über GitHub-Releases: suchen, herunterladen, prüfen, installieren, neu starten.
//!
//! Ablauf für die App: `check` im Hintergrund, nach Zustimmung `download`, danach `launch_installer`
//! und die App normal beenden. Der gestartete Helfer wartet auf ihr Ende und startet sie wieder.

mod install;

pub use install::{InstallKind, Outcome, detect, launch_installer, take_outcome};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Einzige Stelle, an der das GitHub-Repository festgelegt ist.
pub const REPO: &str = "jayjojayson/PixelFlop";
const SUMS: &str = "SHA256SUMS";
const SIG: &str = "SHA256SUMS.minisig";
/// Kein Paket ist auch nur annähernd so groß; begrenzt fehlerhafte Antworten.
const MAX_SIZE: u64 = 1 << 30;

/// Öffentlicher minisign-Schlüssel, beim Bauen über `PIXELFLOP_UPDATE_PUBKEY` gesetzt.
/// Ist er vorhanden, werden nur signierte Updates angenommen.
const PUBKEY: Option<&str> = option_env!("PIXELFLOP_UPDATE_PUBKEY");

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    Offline(String),
    BadResponse,
    Checksum,
    Signature,
    Cancelled,
    Io(String),
    Unsupported,
}
impl Error {
    pub fn message(&self, de: bool) -> String {
        match (self, de) {
            (Error::Offline(e), true) => format!("GitHub ist nicht erreichbar ({e})."),
            (Error::Offline(e), false) => format!("GitHub cannot be reached ({e})."),
            (Error::BadResponse, true) => "GitHub hat unerwartet geantwortet.".into(),
            (Error::BadResponse, false) => "Unexpected response from GitHub.".into(),
            (Error::Checksum, true) => "Das Paket ist beschädigt: Die Prüfsumme stimmt nicht. Es wurde nichts installiert.".into(),
            (Error::Checksum, false) => "The package is damaged: checksum mismatch. Nothing was installed.".into(),
            (Error::Signature, true) => "Die Signatur des Updates ist ungültig. Es wurde nichts installiert.".into(),
            (Error::Signature, false) => "The update's signature is invalid. Nothing was installed.".into(),
            (Error::Cancelled, true) => "Abgebrochen.".into(),
            (Error::Cancelled, false) => "Cancelled.".into(),
            (Error::Io(e), true) => format!("Dateifehler: {e}"),
            (Error::Io(e), false) => format!("File error: {e}"),
            (Error::Unsupported, true) => "Diese Installation kann sich nicht selbst aktualisieren.".into(),
            (Error::Unsupported, false) => "This installation cannot update itself.".into(),
        }
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e.to_string())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub page: String,
    /// Paket für diese Installation; ohne Wert bleibt nur der Weg über die Webseite.
    pub asset: Option<Asset>,
    sums: Option<Asset>,
    sig: Option<Asset>,
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}
#[derive(Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    state: Option<String>,
}

pub struct Client {
    agent: ureq::Agent,
    api: String,
    /// Alle Downloads müssen mit dieser Adresse beginnen.
    prefix: String,
}

impl Default for Client {
    fn default() -> Self {
        Self::with_base("https://api.github.com", &format!("https://github.com/{REPO}/"), true)
    }
}

impl Client {
    fn with_base(api: &str, prefix: &str, https_only: bool) -> Self {
        let agent = ureq::Agent::config_builder()
            .https_only(https_only)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .user_agent(concat!("PixelFlop/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Self { agent, api: api.into(), prefix: prefix.into() }
    }

    fn get(&self, url: &str) -> Result<ureq::http::Response<ureq::Body>, Error> {
        self.agent.get(url).call().map_err(|e| Error::Offline(e.to_string()))
    }
    fn small(&self, a: &Asset) -> Result<String, Error> {
        let mut s = String::new();
        self.get(&a.url)?.into_body().into_reader().take(1 << 20).read_to_string(&mut s).map_err(|_| Error::BadResponse)?;
        Ok(s)
    }

    /// Liefert ein Release, wenn es neuer als `current` ist und seine Pakete vollständig sind.
    pub fn check(&self, current: &str, kind: &InstallKind) -> Result<Option<Release>, Error> {
        let url = format!("{}/repos/{REPO}/releases/latest", self.api);
        let r = match self.agent.get(&url).header("Accept", "application/vnd.github+json").call() {
            Ok(r) => r,
            // Noch kein Release veröffentlicht.
            Err(ureq::Error::StatusCode(404)) => return Ok(None),
            Err(e) => return Err(Error::Offline(e.to_string())),
        };
        let mut body = String::new();
        r.into_body().into_reader().take(4 << 20).read_to_string(&mut body).map_err(|_| Error::BadResponse)?;
        let api: ApiRelease = serde_json::from_str(&body).map_err(|_| Error::BadResponse)?;
        Ok(self.select(api, current, kind))
    }

    fn select(&self, r: ApiRelease, current: &str, kind: &InstallKind) -> Option<Release> {
        let version = r.tag_name.trim_start_matches(['v', 'V']).to_string();
        if r.draft || r.prerelease || !is_newer(&version, current) {
            return None;
        }
        let find = |f: &dyn Fn(&str) -> bool| {
            r.assets
                .iter()
                .find(|a| f(&a.name) && a.state.as_deref().is_none_or(|s| s == "uploaded") && a.browser_download_url.starts_with(&self.prefix))
                .map(|a| Asset { name: a.name.clone(), url: a.browser_download_url.clone(), size: a.size })
        };
        let sums = find(&|n| n == SUMS);
        let sig = find(&|n| n == SIG);
        // Prüfsummen lädt der Workflow zuletzt hoch. Fehlen sie, wird noch gebaut.
        sums.as_ref()?;
        let asset = kind.suffix().and_then(|s| find(&|n| n.ends_with(s)));
        if asset.is_none() && kind.suffix().is_some() {
            return None;
        }
        Some(Release { version, notes: r.body.unwrap_or_default(), page: r.html_url, asset, sums, sig })
    }

    /// Lädt das Paket nach `dir` und prüft es. Eine Datei bleibt nur bei Erfolg zurück.
    pub fn download(&self, r: &Release, dir: &Path, progress: &dyn Fn(u64, u64), cancel: &AtomicBool) -> Result<PathBuf, Error> {
        let (Some(a), Some(sums)) = (&r.asset, &r.sums) else { return Err(Error::Unsupported) };
        // Der Name kommt aus dem Netz und darf keinen Pfad enthalten.
        if a.name.contains(['/', '\\', ':']) || a.name.starts_with('.') || a.size > MAX_SIZE {
            return Err(Error::BadResponse);
        }
        let sums = self.small(sums)?;
        if let Some(k) = PUBKEY.filter(|k| !k.is_empty()) {
            let sig = self.small(r.sig.as_ref().ok_or(Error::Signature)?)?;
            verify_signature(k, &sig, sums.as_bytes())?;
        }
        let want = expected_sum(&sums, &a.name).ok_or(Error::Checksum)?;
        std::fs::create_dir_all(dir)?;
        let path = dir.join(&a.name);
        let part = dir.join(format!("{}.part", a.name));
        let run = || -> Result<(), Error> {
            let mut src = self.get(&a.url)?.into_body().into_reader().take(MAX_SIZE);
            let mut f = std::fs::File::create(&part)?;
            let (mut hash, mut buf, mut n) = (Sha256::new(), vec![0u8; 1 << 16], 0u64);
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err(Error::Cancelled);
                }
                let k = src.read(&mut buf).map_err(|e| Error::Offline(e.to_string()))?;
                if k == 0 {
                    break;
                }
                f.write_all(&buf[..k])?;
                hash.update(&buf[..k]);
                n += k as u64;
                progress(n, a.size);
            }
            f.sync_all()?;
            if hex(&hash.finalize()) != want {
                return Err(Error::Checksum);
            }
            std::fs::rename(&part, &path)?;
            Ok(())
        };
        run().inspect_err(|_| {
            let _ = std::fs::remove_file(&part);
        })?;
        Ok(path)
    }
}

fn verify_signature(key: &str, sig: &str, data: &[u8]) -> Result<(), Error> {
    let k = minisign_verify::PublicKey::from_base64(key.trim()).map_err(|_| Error::Signature)?;
    let s = minisign_verify::Signature::decode(sig).map_err(|_| Error::Signature)?;
    k.verify(data, &s, false).map_err(|_| Error::Signature)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|v| format!("{v:02x}")).collect()
}

/// Sucht die Prüfsumme einer Datei in der Ausgabe von `sha256sum`.
fn expected_sum(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (h, n) = l.trim().split_once(char::is_whitespace)?;
        (n.trim_start().trim_start_matches('*') == name && h.len() == 64).then(|| h.to_lowercase())
    })
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (semver::Version::parse(candidate), semver::Version::parse(current)) {
        (Ok(a), Ok(b)) => a > b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    #[test]
    fn versions() {
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("0.10.0", "0.9.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.2.0"));
        assert!(!is_newer("quatsch", "0.2.0"));
    }

    /// Kleiner HTTP-Server mit festen Antworten.
    fn serve(routes: Vec<(String, Vec<u8>)>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let b = base.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = s.unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let path = line.split(' ').nth(1).unwrap_or("").to_string();
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap_or(0) <= 2 {
                        break;
                    }
                }
                let hit = routes.iter().find(|x| x.0 == path);
                let (code, body) = hit.map_or(("404 Not Found", vec![]), |x| ("200 OK", x.1.clone()));
                let body = String::from_utf8(body.clone()).map(|t| t.replace("BASE", &b).into_bytes()).unwrap_or(body);
                let _ = write!(s, "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(&body);
            }
        });
        base
    }

    fn release(with_sums: bool) -> Vec<u8> {
        let sums = if with_sums { r#",{"name":"SHA256SUMS","browser_download_url":"BASE/dl/SHA256SUMS","size":10}"# } else { "" };
        format!(
            r#"{{"tag_name":"v9.0.0","html_url":"BASE/page","body":"Neu","assets":[
            {{"name":"PixelFlop-9.0.0-linux-x86_64.AppImage","browser_download_url":"BASE/dl/app","size":5}}{sums}]}}"#
        )
        .into_bytes()
    }
    fn setup(sum_ok: bool, with_sums: bool) -> Client {
        let data = b"Paket".to_vec();
        let h = if sum_ok { hex(&Sha256::digest(&data)) } else { "0".repeat(64) };
        let base = serve(vec![
            (format!("/repos/{REPO}/releases/latest"), release(with_sums)),
            ("/dl/app".into(), data),
            ("/dl/SHA256SUMS".into(), format!("{h}  PixelFlop-9.0.0-linux-x86_64.AppImage\n").into_bytes()),
        ]);
        Client::with_base(&base, &format!("{base}/dl/"), false)
    }
    fn kind() -> InstallKind {
        InstallKind::AppImage("/x/PixelFlop.AppImage".into())
    }

    #[test]
    fn finds_downloads_and_verifies() {
        let c = setup(true, true);
        let r = c.check("0.1.0", &kind()).unwrap().unwrap();
        assert_eq!((r.version.as_str(), r.notes.as_str()), ("9.0.0", "Neu"));
        assert!(c.check("9.0.0", &kind()).unwrap().is_none());
        let d = tempfile::tempdir().unwrap();
        let p = c.download(&r, d.path(), &|_, _| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!(std::fs::read(p).unwrap(), b"Paket");
        let e = c.download(&r, d.path(), &|_, _| {}, &AtomicBool::new(true));
        assert_eq!(e, Err(Error::Cancelled));
    }
    #[test]
    fn rejects_wrong_checksum() {
        let c = setup(false, true);
        let r = c.check("0.1.0", &kind()).unwrap().unwrap();
        let d = tempfile::tempdir().unwrap();
        assert_eq!(c.download(&r, d.path(), &|_, _| {}, &AtomicBool::new(false)), Err(Error::Checksum));
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0, "keine Reste");
    }
    #[test]
    fn waits_until_the_release_is_complete() {
        assert!(setup(true, false).check("0.1.0", &kind()).unwrap().is_none());
        // Paket für dieses System fehlt noch.
        assert!(setup(true, true).check("0.1.0", &InstallKind::Windows).unwrap().is_none());
    }
    #[test]
    fn foreign_download_addresses_are_ignored() {
        let mut c = setup(true, true);
        c.prefix = "https://github.com/".into();
        assert!(c.check("0.1.0", &kind()).unwrap().is_none());
    }
    #[test]
    fn no_release_yet() {
        let base = serve(vec![]);
        assert_eq!(Client::with_base(&base, &base, false).check("0.1.0", &kind()), Ok(None));
    }
    #[test]
    fn bad_signature_is_rejected() {
        assert_eq!(verify_signature("RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3", "kaputt", b"x"), Err(Error::Signature));
    }
}
