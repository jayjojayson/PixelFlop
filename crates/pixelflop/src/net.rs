//! MCP über HTTP: Zugang zum offenen Fenster von anderen Rechnern im Netz.
//!
//! `POST /mcp` spricht „Streamable HTTP“, auch in der zustandslosen Fassung vom 28. Juli 2026. Für ältere
//! Clients gibt es dazu `GET /sse` mit `POST /messages`. Ohne Schlüssel beantwortet der Server nichts.

use crate::app::App;
use crate::bridge::{Poster, Stop, write_private};
use crate::mcp::{LEGACY, MODERN, Server, VERSION, unbase64};
use crate::settings::dirs;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Error, Read, Result, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

pub const PORT: u16 = 7425;
const MAX_HEAD: u64 = 32 << 10;
const MAX_BODY: usize = 16 << 20;
const MAX_CLIENTS: usize = 48;

/// Laufender Netzwerkzugang.
pub struct Net {
    pub port: u16,
    stop: Stop,
}
struct Shared {
    poster: Poster,
    key: String,
    ask: bool,
    stop: Stop,
    clients: AtomicUsize,
    /// Offene Ereignisströme älterer Clients.
    streams: Mutex<HashMap<String, Sender<Value>>>,
}
impl Net {
    pub fn start(poster: Poster, port: u16, key: String, ask: bool) -> Result<Net> {
        let l = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))?;
        let port = l.local_addr()?.port();
        // Der wartende Faden schaut regelmäßig nach, ob er aufhören soll, und gibt den Anschluss dann frei.
        l.set_nonblocking(true)?;
        let stop = Stop::default();
        let s = Arc::new(Shared { poster, key, ask, stop: stop.clone(), clients: AtomicUsize::new(0), streams: Mutex::default() });
        std::thread::spawn(move || {
            while !s.stop.on() {
                let Ok((c, _)) = l.accept() else {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                };
                if s.clients.fetch_add(1, Ordering::Relaxed) >= MAX_CLIENTS {
                    s.clients.fetch_sub(1, Ordering::Relaxed);
                    continue;
                }
                let s = s.clone();
                std::thread::spawn(move || {
                    let _ = c.set_nonblocking(false).and_then(|()| talk(&c, &s));
                    let _ = c.shutdown(Shutdown::Both);
                    s.clients.fetch_sub(1, Ordering::Relaxed);
                });
            }
        });
        Ok(Net { port, stop })
    }
}
impl Drop for Net {
    fn drop(&mut self) {
        self.stop.set();
    }
}

fn key_file() -> Option<PathBuf> {
    dirs().map(|d| d.config.join("network-key"))
}
/// Schlüssel für den Zugang. Beim ersten Mal oder mit `fresh` entsteht ein neuer.
pub fn key(fresh: bool) -> Result<String> {
    let f = key_file().ok_or_else(|| Error::other("no data folder"))?;
    if let (false, Ok(k)) = (fresh, std::fs::read_to_string(&f)) {
        if k.trim().len() >= 32 {
            return Ok(k.trim().into());
        }
    }
    let mut b = [0u8; 24];
    getrandom::fill(&mut b).map_err(|e| Error::other(e.to_string()))?;
    let k: String = b.iter().map(|b| format!("{b:02x}")).collect();
    write_private(&f, k.as_bytes())?;
    Ok(k)
}
/// Adresse dieses Rechners im Netz. Dafür wird nichts gesendet, das System wählt nur den Weg.
pub fn own_address() -> Option<String> {
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then(|| ip.to_string())
}

impl App {
    /// Öffnet, schließt oder erneuert den Netzwerkzugang nach den Einstellungen.
    pub fn sync_net(&mut self) {
        self.net = None;
        self.net_error = None;
        if !self.set.ai.net {
            return;
        }
        let port = self.set.ai.net_port;
        // Nach einem Neustart braucht der alte Faden einen Moment, bis der Anschluss frei ist.
        let start = |a: &App| key(false).and_then(|k| Net::start(a.poster(), port, k, a.set.ai.net_ask));
        let mut r = start(self);
        for _ in 0..8 {
            if !matches!(&r, Err(e) if e.kind() == std::io::ErrorKind::AddrInUse) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
            r = start(self);
        }
        match r {
            Ok(n) => self.net = Some(n),
            Err(e) => self.net_error = Some(e.to_string()),
        }
    }
}

struct Request {
    method: String,
    path: String,
    query: String,
    head: HashMap<String, String>,
    body: Vec<u8>,
}
impl Request {
    fn head(&self, n: &str) -> Option<&str> {
        self.head.get(n).map(String::as_str)
    }
}
fn bad(s: &str) -> Error {
    Error::new(std::io::ErrorKind::InvalidData, s)
}
/// Vergleicht ohne verräterische Laufzeit.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |x, (a, b)| x | (a ^ b)) == 0
}
fn send(mut c: &TcpStream, code: u16, kind: &str, more: &str, body: &[u8]) -> Result<()> {
    let word = match code {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Content Too Large",
        _ => "Error",
    };
    let kind = if kind.is_empty() { String::new() } else { format!("Content-Type: {kind}\r\n") };
    let mut o = format!("HTTP/1.1 {code} {word}\r\n{kind}Content-Length: {}\r\n{more}\r\n", body.len()).into_bytes();
    o.extend_from_slice(body);
    c.write_all(&o)
}
fn line(r: &mut impl BufRead, left: &mut u64) -> Result<String> {
    let mut s = String::new();
    let n = r.take(*left).read_line(&mut s)? as u64;
    *left -= n;
    if n > 0 && !s.ends_with('\n') {
        return Err(bad("line"));
    }
    Ok(s.trim_end_matches(['\r', '\n']).into())
}
/// Liest eine Anfrage. Schlüssel und Herkunft prüft er vor dem Inhalt; `None` heißt, die Verbindung ist zu Ende.
fn read(c: &TcpStream, r: &mut BufReader<TcpStream>, s: &Shared) -> Result<Option<Request>> {
    let mut left = MAX_HEAD;
    let first = line(r, &mut left)?;
    let mut w = first.split(' ');
    let (Some(method), Some(target), Some("HTTP/1.1" | "HTTP/1.0")) = (w.next(), w.next(), w.next()) else { return Ok(None) };
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut q = Request { method: method.into(), path: path.into(), query: query.into(), head: HashMap::new(), body: vec![] };
    loop {
        let l = line(r, &mut left)?;
        if l.is_empty() {
            break;
        }
        let (k, v) = l.split_once(':').ok_or_else(|| bad("header"))?;
        let k = k.to_ascii_lowercase();
        // Zwei Längen in einer Anfrage sind ein bekannter Trick.
        if q.head.insert(k.clone(), v.trim().into()).is_some() && matches!(k.as_str(), "content-length" | "transfer-encoding" | "authorization") {
            return Err(bad("header"));
        }
    }
    let end = |code, more: &str, m: &str| send(c, code, "application/json", &format!("Connection: close\r\n{more}"), json!({"error": m}).to_string().as_bytes()).map(|()| None);
    // Webseiten im Browser haben hier nichts verloren.
    if q.head.contains_key("origin") {
        return end(403, "", "Requests from web pages are not allowed.");
    }
    let given = q.head("authorization").and_then(|a| a.split_once(' ')).filter(|a| a.0.eq_ignore_ascii_case("bearer")).map(|a| a.1.trim());
    if !given.is_some_and(|k| same(k, &s.key)) {
        std::thread::sleep(Duration::from_millis(300));
        return end(401, "WWW-Authenticate: Bearer\r\n", "Send the access key from the PixelFlop settings as header: Authorization: Bearer <key>");
    }
    if q.head("expect").is_some_and(|e| e.eq_ignore_ascii_case("100-continue")) {
        (&*c).write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    if let Some(e) = q.head("transfer-encoding") {
        if !e.eq_ignore_ascii_case("chunked") || q.head.contains_key("content-length") {
            return Err(bad("encoding"));
        }
        loop {
            let l = line(r, &mut 256)?;
            let n = usize::from_str_radix(l.split(';').next().unwrap_or_default().trim(), 16).map_err(|_| bad("chunk"))?;
            if n > MAX_BODY - q.body.len() {
                return end(413, "", "Request too large.");
            }
            if n == 0 {
                while !line(r, &mut 4096)?.is_empty() {}
                break;
            }
            let at = q.body.len();
            q.body.resize(at + n, 0);
            r.read_exact(&mut q.body[at..])?;
            line(r, &mut 2)?;
        }
    } else if let Some(n) = q.head("content-length") {
        let n: usize = n.parse().map_err(|_| bad("length"))?;
        if n > MAX_BODY {
            return end(413, "", "Request too large.");
        }
        q.body.resize(n, 0);
        r.read_exact(&mut q.body)?;
    }
    Ok(Some(q))
}

fn talk(c: &TcpStream, s: &Shared) -> Result<()> {
    c.set_nodelay(true)?;
    c.set_write_timeout(Some(Duration::from_secs(30)))?;
    let mut r = BufReader::new(c.try_clone()?);
    let mut first = true;
    loop {
        c.set_read_timeout(Some(Duration::from_secs(if first { 10 } else { 90 })))?;
        first = false;
        let q = match read(c, &mut r, s) {
            Ok(Some(q)) => q,
            Ok(None) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => return send(c, 400, "", "Connection: close\r\n", b""),
            Err(e) => return Err(e),
        };
        if s.stop.on() {
            return Ok(());
        }
        match (q.method.as_str(), q.path.trim_end_matches('/')) {
            ("POST", "/mcp") => {
                let (code, body) = answer(c, s, &q);
                match body {
                    None => send(c, code, "", "", b"")?,
                    // Wer nur Ereignisse annimmt, bekommt die Antwort als einziges Ereignis.
                    Some(b) if code == 200 && q.head("accept").is_some_and(|a| a.contains("text/event-stream") && !a.contains("json") && !a.contains("*/*")) => {
                        send(c, 200, "text/event-stream", "Cache-Control: no-store\r\n", format!("event: message\ndata: {b}\n\n").as_bytes())?;
                    }
                    Some(b) => send(c, code, "application/json", "Cache-Control: no-store\r\n", b.to_string().as_bytes())?,
                }
            }
            ("GET", "/sse") => return stream(c, s),
            ("POST", "/messages") => {
                let id = q.query.split('&').find_map(|p| p.strip_prefix("sessionId=")).unwrap_or_default();
                let tx = s.streams.lock().unwrap_or_else(PoisonError::into_inner).get(id).cloned();
                let Some(tx) = tx else {
                    send(c, 404, "", "", b"")?;
                    continue;
                };
                send(c, 202, "text/plain", "", b"Accepted")?;
                if let Some(v) = work(c, s, &q.body) {
                    let _ = tx.send(v);
                }
            }
            (_, "/mcp") => send(c, 405, "", "Allow: POST\r\n", b"")?,
            (_, "/sse") => send(c, 405, "", "Allow: GET\r\n", b"")?,
            (_, "/messages") => send(c, 405, "", "Allow: POST\r\n", b"")?,
            _ => send(c, 404, "", "", b"")?,
        }
        if q.head("connection").is_some_and(|v| v.eq_ignore_ascii_case("close")) {
            return Ok(());
        }
    }
}

/// Führt eine Anfrage aus. Legt der Client vorher auf, verfällt sie, auch eine offene Nachfrage im Fenster.
fn work(c: &TcpStream, s: &Shared, body: &[u8]) -> Option<Value> {
    let text = String::from_utf8_lossy(body);
    let gone = Stop::default();
    let done = Stop::default();
    let _ = c.set_read_timeout(Some(Duration::from_millis(100)));
    std::thread::scope(|x| {
        x.spawn(|| {
            while !done.on() {
                let mut b = [0];
                match c.peek(&mut b) {
                    Ok(0) => return gone.set(),
                    Ok(_) => std::thread::sleep(Duration::from_millis(100)),
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {}
                    Err(_) => return gone.set(),
                }
                if s.stop.on() {
                    return gone.set();
                }
            }
        });
        let mut m = Server::guest(s.poster.clone(), s.ask, gone.clone());
        // Fassungen bis März 2025 dürfen mehrere Anfragen auf einmal schicken.
        let r = match serde_json::from_str::<Vec<Value>>(&text) {
            Ok(v) if !v.is_empty() => Some(v.iter().filter_map(|q| m.answer(&q.to_string())).collect::<Vec<_>>()).filter(|v| !v.is_empty()).map(Value::Array),
            _ => m.answer(&text),
        };
        done.set();
        r
    })
}

/// Prüft die Angaben im Kopf gegen den Inhalt und wählt den passenden Statuscode.
fn answer(c: &TcpStream, s: &Shared, q: &Request) -> (u16, Option<Value>) {
    let b: Value = serde_json::from_slice(&q.body).unwrap_or_default();
    let fail = |code: i64, m: &str, data: Value| {
        let mut e = json!({"jsonrpc": "2.0", "id": b["id"], "error": {"code": code, "message": m}});
        if !data.is_null() {
            e["error"]["data"] = data;
        }
        (400, Some(e))
    };
    let head = q.head("mcp-protocol-version");
    let meta = b["params"]["_meta"][VERSION].as_str();
    if let Some(v) = head.filter(|v| *v != MODERN && !LEGACY.contains(v)) {
        let all: Vec<_> = std::iter::once(MODERN).chain(LEGACY).collect();
        return fail(-32022, "Unsupported protocol version", json!({"supported": all, "requested": v}));
    }
    let modern = meta.is_some() || head == Some(MODERN);
    if modern {
        let method = b["method"].as_str();
        let name = match method {
            Some("tools/call") => b["params"]["name"].as_str(),
            _ => None,
        };
        if head != meta && !(meta.is_none() && b.get("id").is_none()) {
            return fail(-32020, "Header mismatch: MCP-Protocol-Version", Value::Null);
        }
        if q.head("mcp-method") != method {
            return fail(-32020, "Header mismatch: Mcp-Method", Value::Null);
        }
        if name.is_some() && q.head("mcp-name").and_then(plain).as_deref() != name {
            return fail(-32020, "Header mismatch: Mcp-Name", Value::Null);
        }
    }
    let Some(r) = work(c, s, &q.body) else { return (202, None) };
    let code = match r["error"]["code"].as_i64() {
        Some(-32601) if modern => 404,
        Some(-32700 | -32600 | -32022) => 400,
        _ => 200,
    };
    (code, Some(r))
}
/// Wert einer Kopfzeile, bei Bedarf aus Base64.
fn plain(s: &str) -> Option<String> {
    match s.strip_prefix("=?base64?").and_then(|s| s.strip_suffix("?=")) {
        Some(b) => String::from_utf8(unbase64(b)?).ok(),
        None => Some(s.into()),
    }
}

/// Ereignisstrom älterer Clients: nennt zuerst die Adresse für Anfragen, danach kommen die Antworten.
fn stream(mut c: &TcpStream, s: &Shared) -> Result<()> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|e| Error::other(e.to_string()))?;
    let id: String = b.iter().map(|b| format!("{b:02x}")).collect();
    let (tx, rx) = channel();
    s.streams.lock().unwrap_or_else(PoisonError::into_inner).insert(id.clone(), tx);
    let mut run = || {
        write!(c, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nevent: endpoint\ndata: /messages?sessionId={id}\n\n")?;
        let mut idle = 0;
        while !s.stop.on() {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(v) => write!(c, "event: message\ndata: {v}\n\n")?,
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    idle += 1;
                    if idle % 20 == 0 {
                        c.write_all(b": ping\n\n")?;
                    }
                }
            }
        }
        Ok(())
    };
    let r = run();
    s.streams.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_values_may_be_base64() {
        assert_eq!(plain("view_image").as_deref(), Some("view_image"));
        assert_eq!(plain("=?base64?w7Y=?=").as_deref(), Some("ö"));
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
    }
}
