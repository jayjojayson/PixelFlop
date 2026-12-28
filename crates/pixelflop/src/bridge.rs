//! Verbindung zwischen Hintergrundfäden und dem Programm. Assistent, Skripte und fremde MCP-Clients
//! schicken ihre Aufrufe hierher; ausgeführt werden sie im Hauptfaden, sobald dort Ruhe ist.

use crate::app::{App, Done};
use crate::canvas::Act;
use crate::lang::t;
use crate::mcp::{self, Out, Server};
use crate::remote::Res;
use crate::settings::dirs;
use eframe::egui::{Context, UserAttentionType, ViewportCommand};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

/// Bricht laufende Arbeit ab.
#[derive(Clone, Default, Debug)]
pub struct Stop(Arc<AtomicBool>);
impl Stop {
    pub fn set(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn same(&self, o: &Stop) -> bool {
        Arc::ptr_eq(&self.0, &o.0)
    }
    pub fn on(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}
/// Text eines Abbruchs; wird nirgends angezeigt.
pub const STOPPED: &str = "stopped";

/// Erweiterung, für die ein Aufruf kommt.
#[derive(Clone, Debug)]
pub struct Who {
    pub name: Arc<str>,
    /// Darf nach Dateien fragen.
    pub files: bool,
}

pub struct Call {
    pub name: String,
    pub args: Value,
    /// Vor Zugriffen auf Dateien erst nachfragen.
    ask: bool,
    pub who: Option<Who>,
    stop: Stop,
    reply: Sender<Res<Out>>,
}
impl Call {
    /// Greift auf Dateien zu oder verwirft Arbeit.
    fn risky(&self) -> bool {
        matches!(self.name.as_str(), "open_image" | "save_image" | "place_image" | "close_image" | "open_model" | "save_model" | "close_model" | "save_animation")
            || crate::photos::tools::NAMES.contains(&self.name.as_str())
            // Ein Pfad schreibt eine Datei, ohne ihn ist es nur ein Blick.
            || matches!(self.name.as_str(), "render_model" | "flat_pattern" | "nest_parts" | "mill_part" | "slice_model" | "laser_cut") && !self.args["path"].is_null()
            || self.name == "render_model" && ["environment_image", "background_photo"].iter().any(|k| !self.args[*k].is_null())
    }
    /// Verstößt der Aufruf einer Erweiterung gegen ihre Rechte?
    fn barred(&self) -> bool {
        // Schritte können Dateien verknüpfen, die später still nachgeladen würden.
        fn links(v: &Value) -> bool {
            match v {
                Value::Array(a) => a.iter().any(links),
                Value::Object(o) => o.contains_key("link") || o.get("type").is_some_and(|t| t == "link") || o.contains_key("stamp") || o.values().any(links),
                _ => false,
            }
        }
        self.who.as_ref().is_some_and(|w| self.risky() && !w.files || matches!(self.name.as_str(), "run_steps" | "add_feature" | "edit_step") && links(&self.args))
    }
}

/// Schickt Arbeit aus einem anderen Faden an das Programm.
#[derive(Clone)]
pub struct Poster {
    who: Option<Who>,
    tx: Sender<(String, Done)>,
    ctx: Context,
}
impl Poster {
    /// Derselbe Weg für eine Erweiterung.
    pub fn for_ext(self, who: Who) -> Poster {
        Poster { who: Some(who), ..self }
    }
    pub fn post(&self, f: impl FnOnce(&mut App) + Send + 'static) {
        let _ = self.tx.send((String::new(), Box::new(f)));
        self.ctx.request_repaint();
    }
    /// Ruft ein Werkzeug auf und wartet auf das Ergebnis.
    pub fn call(&self, name: &str, args: Value, ask: bool, stop: &Stop) -> Res<Out> {
        let (reply, rx) = channel();
        let c = Call { name: name.into(), args, ask: ask || self.who.is_some(), who: self.who.clone(), stop: stop.clone(), reply };
        self.post(move |a| a.calls.push_back(c));
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(r) => return r,
                Err(RecvTimeoutError::Disconnected) => return Err(STOPPED.into()),
                Err(RecvTimeoutError::Timeout) if stop.on() => return Err(STOPPED.into()),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

impl App {
    pub fn poster(&self) -> Poster {
        Poster { who: None, tx: self.tx.clone(), ctx: self.ctx.clone() }
    }
    /// Führt wartende Aufrufe aus, solange niemand sonst am Bild arbeitet.
    pub fn calls_tick(&mut self) {
        while !self.calls.is_empty() {
            if self.dialog.is_some() || !self.busy.is_empty() || self.actions.playing() || !matches!(self.act, Act::None) || self.asked.is_some() {
                return;
            }
            let Some(c) = self.calls.pop_front() else { return };
            if c.stop.on() {
                continue;
            }
            if c.barred() {
                let _ = c.reply.send(Err(t("Diese Erweiterung darf keine Dateien öffnen, speichern oder schließen.", "This extension may not open, save or close files.").into()));
                continue;
            }
            if c.ask && c.risky() {
                self.asked = Some(c);
                // Liegt das Fenster im Hintergrund, macht das Symbol auf die Nachfrage aufmerksam.
                self.ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(UserAttentionType::Informational));
                self.ctx.request_repaint();
                return;
            }
            self.answer(c);
        }
    }
    fn answer(&mut self, c: Call) {
        // Farben gehören der Person vor dem Bildschirm, nicht dem Aufruf.
        let ink = (self.fg, self.bg);
        let r = mcp::exec(self, &c.name, c.args);
        (self.fg, self.bg) = ink;
        let _ = c.reply.send(r);
        self.ctx.request_repaint();
    }
    /// Antwort auf die Nachfrage vor einem Dateizugriff.
    pub fn allow(&mut self, yes: bool) {
        let Some(c) = self.asked.take() else { return };
        if yes {
            self.answer(c);
        } else {
            let _ = c.reply.send(Err("The user declined this.".into()));
        }
    }
    /// Verwirft eine Nachfrage, deren Auftraggeber abgebrochen wurde.
    pub fn asked_tick(&mut self) {
        if self.asked.as_ref().is_some_and(|c| c.stop.on()) {
            self.asked = None;
        }
    }
    /// Öffnet oder schließt den Zugang für MCP-Clients zum laufenden Fenster.
    pub fn sync_live(&mut self) {
        if !self.set.ai.live {
            self.live = None;
        } else if self.live.is_none() {
            match Live::start(self.poster()) {
                Ok(l) => self.live = Some(l),
                Err(e) => {
                    self.set.ai.live = false;
                    self.error(e.to_string());
                }
            }
        }
    }
}

fn live_file() -> Option<PathBuf> {
    dirs().map(|d| d.data.join("live.json"))
}
/// Schreibt eine Datei, die nur der angemeldete Nutzer lesen darf.
pub fn write_private(p: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = p.with_extension(format!("{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let r = o.open(&tmp).and_then(|mut f| f.write_all(data).and_then(|()| f.sync_all())).and_then(|()| std::fs::rename(&tmp, p));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// Zugang für MCP-Clients: nur auf diesem Rechner und nur mit dem Schlüssel aus `live.json`.
pub struct Live {
    port: u16,
    token: String,
    stop: Stop,
}
impl Live {
    pub fn start(p: Poster) -> std::io::Result<Live> {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = l.local_addr()?.port();
        let token = token();
        let file = live_file().ok_or_else(|| std::io::Error::other("no data folder"))?;
        write_private(&file, serde_json::json!({"port": port, "token": token}).to_string().as_bytes())?;
        let stop = Stop::default();
        let (s, t) = (stop.clone(), token.clone());
        std::thread::spawn(move || {
            for c in l.incoming() {
                if s.on() {
                    return;
                }
                let (Ok(c), p, t, s) = (c, p.clone(), t.clone(), s.clone()) else { continue };
                std::thread::spawn(move || _ = talk(c, p, &t, &s));
            }
        });
        Ok(Live { port, token, stop })
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        self.stop.set();
        // Ein Anruf bei sich selbst weckt den wartenden Faden.
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
        // Ein später gestartetes Fenster kann die Datei schon übernommen haben.
        if let Some(f) = live_file().filter(|f| std::fs::read_to_string(f).is_ok_and(|s| s.contains(&self.token))) {
            let _ = std::fs::remove_file(f);
        }
    }
}
/// 128 zufällige Bit vom Betriebssystem, über die Schlüssel der Standardbibliothek.
fn token() -> String {
    use std::hash::{BuildHasher, RandomState};
    (0..2).map(|i| format!("{:016x}", RandomState::new().hash_one((i, std::time::SystemTime::now())))).collect()
}
fn talk(c: TcpStream, p: Poster, token: &str, stop: &Stop) -> std::io::Result<()> {
    c.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut out = c.try_clone()?;
    let mut lines = BufReader::new(std::io::Read::take(c.try_clone()?, 1 << 10)).lines();
    // Die erste Zeile muss der Schlüssel sein; Browser und Fremde kommen so nicht weiter.
    if lines.next().and_then(Result::ok).as_deref() != Some(token) {
        return c.shutdown(Shutdown::Both);
    }
    writeln!(out, "ok")?;
    c.set_read_timeout(None)?;
    let mut s = Server::live(p);
    for line in BufReader::new(c).lines() {
        let line = line?;
        if stop.on() {
            break;
        }
        if !line.trim().is_empty() {
            if let Some(r) = s.answer(&line) {
                writeln!(out, "{r}")?;
            }
        }
    }
    out.shutdown(Shutdown::Both)
}

/// Verbindet Standardein- und -ausgabe mit dem offenen Fenster. `false`, wenn keines erreichbar ist.
pub fn pipe() -> bool {
    let Some(c) = connect() else { return false };
    let Ok(mut to) = c.try_clone() else { return false };
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines() {
            let Ok(l) = l else { break };
            if writeln!(to, "{l}").is_err() {
                break;
            }
        }
        let _ = to.shutdown(Shutdown::Write);
    });
    let out = std::io::stdout();
    for l in BufReader::new(c).lines() {
        let Ok(l) = l else { break };
        let mut o = out.lock();
        if writeln!(o, "{l}").and_then(|()| o.flush()).is_err() {
            break;
        }
    }
    true
}
fn connect() -> Option<TcpStream> {
    let v: Value = serde_json::from_slice(&std::fs::read(live_file()?).ok()?).ok()?;
    let mut c = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, v["port"].as_u64()? as u16).into(), Duration::from_secs(2)).ok()?;
    writeln!(c, "{}", v["token"].as_str()?).ok()?;
    c.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    // Byteweise, damit nichts von den folgenden Antworten im Puffer hängen bleibt.
    let mut b = [0; 3];
    std::io::Read::read_exact(&mut c, &mut b).ok()?;
    c.set_read_timeout(None).ok()?;
    (&b == b"ok\n").then_some(c)
}
