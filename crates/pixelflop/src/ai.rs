//! Anbindung von Sprachmodellen: lokal auf diesem Rechner oder über einen Onlinedienst.
//!
//! Drei Sprachen decken alle Anbieter ab: die Messages-API, die Responses-API und das Chat-Format,
//! das auch Ollama, LM Studio und die meisten anderen lokalen Server verstehen.

use crate::bridge::{STOPPED, Stop, write_private};
use crate::lang::t;
use crate::mcp::{self, Out, base64};
use crate::remote::Res;
use crate::settings::dirs;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Ollama,
    LmStudio,
    Custom,
    Claude,
    Gemini,
    ChatGpt,
    OpenRouter,
    /// Lokaler Bildgenerator mit der verbreiteten Schnittstelle `/sdapi/v1`.
    Diffusion,
}
#[derive(PartialEq, Clone, Copy)]
enum Wire {
    Messages,
    Responses,
    Chat,
}

impl Provider {
    pub const CHAT: [Provider; 7] = [Provider::Ollama, Provider::LmStudio, Provider::Custom, Provider::Claude, Provider::Gemini, Provider::ChatGpt, Provider::OpenRouter];
    /// Wer Bilder erzeugen kann.
    pub const PAINT: [Provider; 4] = [Provider::Diffusion, Provider::Gemini, Provider::ChatGpt, Provider::OpenRouter];

    pub fn name(self) -> &'static str {
        match self {
            Provider::Ollama => "Ollama",
            Provider::LmStudio => "LM Studio",
            Provider::Custom => t("Eigener Server", "Custom Server"),
            Provider::Claude => "Claude",
            Provider::Gemini => "Gemini",
            Provider::ChatGpt => "ChatGPT",
            Provider::OpenRouter => "OpenRouter",
            Provider::Diffusion => "Stable Diffusion",
        }
    }
    pub fn local(self) -> bool {
        matches!(self, Provider::Ollama | Provider::LmStudio | Provider::Custom | Provider::Diffusion)
    }
    pub fn default_url(self) -> &'static str {
        match self {
            Provider::Ollama => "http://localhost:11434/v1",
            Provider::LmStudio => "http://localhost:1234/v1",
            Provider::Custom => "http://localhost:8080/v1",
            Provider::Claude => "https://api.anthropic.com/v1",
            Provider::Gemini => "https://generativelanguage.googleapis.com/v1beta",
            Provider::ChatGpt => "https://api.openai.com/v1",
            Provider::OpenRouter => "https://openrouter.ai/api/v1",
            Provider::Diffusion => "http://127.0.0.1:7860",
        }
    }
    fn wire(self) -> Wire {
        match self {
            Provider::Claude => Wire::Messages,
            Provider::ChatGpt => Wire::Responses,
            _ => Wire::Chat,
        }
    }
    /// Wo man bei diesem Dienst einen Schlüssel anlegt.
    pub fn key_page(self) -> Option<&'static str> {
        Some(match self {
            Provider::Claude => "https://platform.claude.com/settings/keys",
            Provider::Gemini => "https://aistudio.google.com/apikey",
            Provider::ChatGpt => "https://platform.openai.com/api-keys",
            Provider::OpenRouter => "https://openrouter.ai/settings/keys",
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Conn {
    /// Leer heißt: die übliche Adresse.
    pub url: String,
    pub model: String,
    pub image_model: String,
    /// Darf das Modell das Bild sehen?
    pub sees: bool,
}
impl Default for Conn {
    fn default() -> Self {
        Self { url: String::new(), model: String::new(), image_model: String::new(), sees: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    pub provider: Provider,
    pub painter: Provider,
    pub conns: BTreeMap<Provider, Conn>,
    /// Zugang für MCP-Clients zum offenen Fenster.
    pub live: bool,
    /// Zugang über das Netzwerk mit Anschluss und Nachfrage vor Dateizugriffen.
    pub net: bool,
    pub net_port: u16,
    pub net_ask: bool,
}
impl Default for AiSettings {
    fn default() -> Self {
        Self { provider: Provider::Ollama, painter: Provider::Diffusion, conns: BTreeMap::new(), live: false, net: false, net_port: crate::net::PORT, net_ask: true }
    }
}
impl AiSettings {
    pub fn conn(&self, p: Provider) -> Conn {
        self.conns.get(&p).cloned().unwrap_or_default()
    }
    pub fn conn_mut(&mut self, p: Provider) -> &mut Conn {
        self.conns.entry(p).or_default()
    }
}

/// Zugangsschlüssel. Sie liegen getrennt von den Einstellungen in einer Datei, die nur der Nutzer lesen darf.
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Keys(BTreeMap<Provider, String>);
impl Keys {
    pub fn load() -> Self {
        dirs().and_then(|d| std::fs::read(d.config.join("keys.json")).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn get(&self, p: Provider) -> &str {
        self.0.get(&p).map_or("", |s| s.as_str())
    }
    pub fn set(&mut self, p: Provider, k: &str) -> std::io::Result<()> {
        let k = k.trim();
        if k.is_empty() { self.0.remove(&p) } else { self.0.insert(p, k.into()) };
        let Some(f) = dirs().map(|d| d.config.join("keys.json")) else { return Ok(()) };
        if self.0.is_empty() {
            return if f.exists() { std::fs::remove_file(f) } else { Ok(()) };
        }
        write_private(&f, &serde_json::to_vec(self)?)
    }
}

/// Alles, was für eine Anfrage nötig ist.
#[derive(Clone)]
pub struct Link {
    pub who: Provider,
    url: String,
    key: String,
    pub model: String,
    pub sees: bool,
}
impl Link {
    pub fn new(set: &AiSettings, keys: &Keys, who: Provider, paint: bool) -> Link {
        let c = set.conn(who);
        let url = if c.url.trim().is_empty() { who.default_url() } else { c.url.trim() };
        Link { who, url: url.trim_end_matches('/').into(), key: keys.get(who).into(), model: if paint { c.image_model } else { c.model }.trim().into(), sees: c.sees }
    }
    /// Was fehlt noch, bevor eine Anfrage Sinn hat?
    pub fn missing(&self, paint: bool) -> Option<&'static str> {
        if self.key.is_empty() && !self.who.local() {
            Some(t("Für diesen Dienst fehlt noch ein Schlüssel. Trage ihn in den Einstellungen unter „KI“ ein.", "This service still needs a key. Enter it in the preferences under “AI”."))
        } else if self.model.is_empty() && !(paint && self.who == Provider::Diffusion) {
            Some(t("Wähle zuerst in den Einstellungen unter „KI“ ein Modell.", "First choose a model in the preferences under “AI”."))
        } else {
            None
        }
    }
    fn chat_url(&self) -> String {
        // Gemini spricht das Chat-Format unter einer eigenen Adresse.
        if self.who == Provider::Gemini { format!("{}/openai", self.url) } else { self.url.clone() }
    }
    fn headers(&self) -> Vec<(&'static str, String)> {
        let mut h = vec![];
        if self.who == Provider::Claude {
            h.push(("anthropic-version", "2026-10-21".into()));
        }
        if !self.key.is_empty() {
            h.push(if self.who == Provider::Claude { ("x-api-key", self.key.clone()) } else { ("Authorization", format!("Bearer {}", self.key)) });
        }
        h
    }
    /// Fragt den Anbieter, welche Modelle er hat.
    pub fn models(&self, paint: bool, stop: &Stop) -> Res<Vec<String>> {
        if self.who == Provider::Diffusion {
            let v = http(format!("{}/sdapi/v1/sd-models", self.url), self.headers(), None, stop)?;
            return Ok(v.as_array().into_iter().flatten().filter_map(|m| m["title"].as_str().map(Into::into)).collect());
        }
        let more = if self.who == Provider::Claude { "?limit=100" } else { "" };
        let v = http(format!("{}/models{more}", self.chat_url()), self.headers(), None, stop)?;
        let list = v["data"].as_array().or(v["models"].as_array()).cloned().unwrap_or_default();
        let mut out: Vec<String> = list
            .iter()
            .filter_map(|m| {
                let id = m["id"].as_str().or(m["name"].as_str())?.trim_start_matches("models/").to_string();
                let draws = m["architecture"]["output_modalities"].as_array().map_or_else(|| ["image", "banana", "flux", "diffusion"].iter().any(|w| id.contains(w)), |o| o.iter().any(|x| x == "image"));
                // Was weder schreibt noch malt, nützt hier nichts.
                let other = ["embed", "whisper", "tts", "audio", "realtime", "transcribe", "moderation", "sora", "veo", "rerank"].iter().any(|w| id.contains(w));
                (draws == paint && !other).then_some(id)
            })
            .collect();
        // Claude nennt die neuesten zuerst, die anderen sortieren unterschiedlich.
        if self.who != Provider::Claude {
            out.sort();
        }
        Ok(out)
    }
}

/// Eine Anfrage, die sich abbrechen lässt. Mit Inhalt ist es ein POST.
pub fn http(url: String, headers: Vec<(&'static str, String)>, body: Option<Value>, stop: &Stop) -> Res<Value> {
    send(url, headers, body, stop).map_err(|f| f.text)
}
/// Gescheiterte Anfrage. Der Code entscheidet, ob ein neuer Versuch lohnt.
#[derive(Debug, Default)]
struct Fail {
    text: String,
    /// Code des Dienstes, 0 für eine leere oder unlesbare Antwort.
    code: Option<u16>,
    /// Pause in Sekunden, um die der Dienst bittet.
    wait: Option<u64>,
}
impl From<String> for Fail {
    fn from(text: String) -> Self {
        Fail { text, ..Fail::default() }
    }
}
impl Fail {
    /// Was der Dienst selbst als Fehler meldet, samt Erklärung.
    fn told(code: u16, why: &str) -> Fail {
        let head = match code {
            401 | 403 => t("Der Schlüssel wurde nicht angenommen.", "The key was not accepted."),
            402 => t("Das Guthaben bei diesem Dienst ist aufgebraucht.", "The credit with this service is used up."),
            404 => t("Dieses Modell oder diese Adresse gibt es dort nicht.", "This model or address does not exist there."),
            429 => t("Der Dienst nimmt gerade keine weiteren Anfragen an. Versuche es später noch einmal.", "The service is not taking more requests right now. Try again later."),
            408 | 500.. => t("Der Dienst ist gerade gestört.", "The service has a problem right now."),
            _ => t("Der Dienst hat die Anfrage abgelehnt.", "The service rejected the request."),
        };
        Fail { text: format!("{head} ({code}) {why}").trim().into(), code: Some(code), wait: None }
    }
    /// Manche Dienste melden einen Fehler auch in einer Antwort, die als gelungen gilt.
    fn inside(v: &Value) -> Option<Fail> {
        let e = [&v["error"], &v["choices"][0]["error"]].into_iter().find(|e| !e.is_null())?;
        let code = e["code"].as_u64().or_else(|| e["code"].as_str()?.parse().ok()).and_then(|c| u16::try_from(c).ok()).unwrap_or(500);
        Some(Fail::told(code, &because(e)))
    }
    fn unread(why: String) -> Fail {
        Fail { text: why, code: Some(0), wait: None }
    }
    /// Lohnt ein neuer Versuch?
    fn passing(&self) -> bool {
        matches!(self.code, Some(0 | 408 | 429 | 500..)) && self.wait.is_none_or(|w| w <= 30)
    }
}
/// Erklärung aus einer Fehlermeldung. Vermittler nennen die eigentliche Ursache in den Zusatzangaben.
fn because(e: &Value) -> String {
    let m = e["message"].as_str().or(e.as_str()).unwrap_or_default();
    let raw = &e["metadata"]["raw"];
    let raw = raw.as_str().map(|r| serde_json::from_str::<Value>(r).ok().and_then(|v| v["error"]["message"].as_str().or(v["message"].as_str()).map(str::to_string)).unwrap_or_else(|| r.into())).unwrap_or_default();
    let who = e["metadata"]["provider_name"].as_str().unwrap_or_default();
    let more = [who, raw.trim()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(": ");
    let all = if more.is_empty() || m.contains(&more) { m.to_string() } else { format!("{m} ({more})") };
    if all.chars().count() > 400 { all.chars().take(400).chain(['…']).collect() } else { all }
}
fn send(url: String, headers: Vec<(&'static str, String)>, body: Option<Value>, stop: &Stop) -> Result<Value, Fail> {
    let (tx, rx) = channel();
    std::thread::spawn(move || _ = tx.send(request(&url, &headers, body)));
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(r) => return r,
            Err(RecvTimeoutError::Disconnected) => return Err(STOPPED.to_string().into()),
            Err(RecvTimeoutError::Timeout) if stop.on() => return Err(STOPPED.to_string().into()),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}
fn request(url: &str, headers: &[(&'static str, String)], body: Option<Value>) -> Result<Value, Fail> {
    // Umleitungen bleiben aus, damit kein Schlüssel an eine andere Adresse geht.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(if body.is_some() { 1800 } else { 30 })))
        .user_agent(concat!("PixelFlop/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let r = match body {
        Some(b) => {
            let mut q = agent.post(url).header("Content-Type", "application/json");
            for (k, v) in headers {
                q = q.header(*k, v);
            }
            q.send(b.to_string())
        }
        None => {
            let mut q = agent.get(url);
            for (k, v) in headers {
                q = q.header(*k, v);
            }
            q.call()
        }
    };
    let mut r = r.map_err(|e| format!("{} {url}: {e}", t("Keine Verbindung zu", "No connection to")))?;
    let code = r.status().as_u16();
    let wait = r.headers().get("retry-after").and_then(|v| v.to_str().ok()?.trim().parse().ok());
    let text = r.body_mut().with_config().limit(256 << 20).read_to_string().map_err(|e| e.to_string())?;
    let v: Option<Value> = serde_json::from_str(&text).ok();
    if (200..300).contains(&code) {
        return v.ok_or_else(|| Fail::unread(format!("{} ({url})", t("Die Antwort war nicht lesbar.", "The response could not be read."))));
    }
    // Die meisten Dienste erklären den Fehler selbst am besten.
    let e = v.as_ref().map(|v| if v.is_array() { &v[0]["error"] } else { &v["error"] });
    let why = e.map(because).filter(|w| !w.is_empty()).unwrap_or_else(|| text.chars().take(200).collect());
    Err(Fail { wait, ..Fail::told(code, &why) })
}

/// Ein Werkzeugaufruf des Modells.
struct Want {
    id: String,
    name: String,
    args: Res<Value>,
}
/// Was der Assistent gerade tut, zur Anzeige im Fenster.
pub enum Event {
    Text(String),
    /// Hinweis, etwa auf einen neuen Versuch.
    Note(String),
    Tool { name: String, args: String },
    Done { ok: bool, text: String, image: Option<Vec<u8>> },
}

/// Ein Gespräch in der Sprache des Anbieters. Der Verlauf wächst nur am Ende.
pub struct Talk {
    link: Link,
    history: Vec<Value>,
    tools: Vec<Value>,
}
const ROUNDS: usize = 80;
/// Pausen in Sekunden vor einem neuen Versuch.
const PAUSES: [u64; 3] = [1, 4, 10];

impl Talk {
    pub fn new(link: Link) -> Self {
        let tools = mcp::tools()
            .into_iter()
            .filter(|t| link.sees || !matches!(t["name"].as_str(), Some("view_image" | "view_model")))
            .map(|t| {
                let (name, text, mut schema) = (t["name"].clone(), t["description"].clone(), t["inputSchema"].clone());
                match link.who.wire() {
                    Wire::Messages => json!({"name": name, "description": text, "input_schema": schema}),
                    Wire::Responses => json!({"type": "function", "name": name, "description": text, "parameters": schema, "strict": false}),
                    Wire::Chat => {
                        // Nicht jeder Server kennt diese Angabe.
                        schema.as_object_mut().map(|o| o.remove("additionalProperties"));
                        json!({"type": "function", "function": {"name": name, "description": text, "parameters": schema}})
                    }
                }
            })
            .collect();
        Self { link, history: vec![], tools }
    }
    pub fn uses(&self, l: &Link) -> bool {
        (self.link.who, &self.link.url, &self.link.model, self.link.sees, &self.link.key) == (l.who, &l.url, &l.model, l.sees, &l.key)
    }
    fn system(&self) -> String {
        let see = if self.link.sees { "" } else { " You cannot see images or models; rely on describe_image and describe_model." };
        format!(
            "You are the assistant inside PixelFlop and work on the images and 3D models that the user has open in front of them. {}{see} \
             Each user message starts with a note about the current image or model. Work on that one unless the user asks for another; \
             if the user wants a 3D object or something to print, use the 3D tools. For images, prefer editable layers over changing existing pixels, and do not save, open or close files unless asked. \
             When done, say in one or two short sentences what you did, in the user's language.",
            mcp::INTRO
        )
    }
    /// Stellt eine Aufgabe und arbeitet, bis das Modell fertig ist.
    pub fn ask(&mut self, text: &str, stop: &Stop, tool: &dyn Fn(&str, Value) -> Res<Out>, say: &dyn Fn(Event)) -> Res<()> {
        let keep = self.history.len();
        self.history.push(match self.link.who.wire() {
            Wire::Messages => json!({"role": "user", "content": [{"type": "text", "text": text}]}),
            _ => json!({"role": "user", "content": text}),
        });
        let mut first = true;
        for _ in 0..ROUNDS {
            let (said, wants) = match self.turn(stop, say) {
                Ok(r) => r,
                Err(e) if e == STOPPED => return Err(e),
                Err(e) => {
                    // Eine gescheiterte Frage soll die nächste nicht stören.
                    if first {
                        self.history.truncate(keep);
                        return Err(e);
                    }
                    return Err(format!("{e} {}", t("Bisherige Schritte bleiben erhalten. Schreibe „weiter“, um hier fortzufahren.", "The steps so far are kept. Write “continue” to go on from here.")));
                }
            };
            first = false;
            if !said.trim().is_empty() {
                say(Event::Text(said.trim().into()));
            }
            if wants.is_empty() {
                return Ok(());
            }
            let mut done = vec![];
            for w in wants {
                let r = match w.args {
                    // Auch nach einem Abbruch braucht jeder Aufruf eine Antwort im Verlauf.
                    _ if stop.on() => Err(STOPPED.into()),
                    Err(e) => Err(e),
                    Ok(a) => {
                        say(Event::Tool { name: w.name.clone(), args: short(&a) });
                        let r = tool(&w.name, a);
                        say(match &r {
                            Ok(Out::Image(b)) => Event::Done { ok: true, text: String::new(), image: Some(b.clone()) },
                            Ok(Out::Json(_)) => Event::Done { ok: true, text: String::new(), image: None },
                            Err(e) => Event::Done { ok: false, text: e.clone(), image: None },
                        });
                        r
                    }
                };
                done.push((w.id, r));
            }
            self.reply(done);
            if stop.on() {
                return Err(STOPPED.into());
            }
        }
        Err(t("Der Assistent hat nach vielen Schritten angehalten. Schreibe „weiter“, wenn er weitermachen soll.", "The assistant stopped after many steps. Write “continue” if it should go on.").into())
    }
    /// Eine Antwort des Modells. Bei vorübergehenden Störungen versucht er es noch einige Male.
    fn turn(&mut self, stop: &Stop, say: &dyn Fn(Event)) -> Res<(String, Vec<Want>)> {
        let mut tries = 0;
        loop {
            let at = self.history.len();
            let e = match self.request(stop).and_then(|v| self.read(v)) {
                Ok(r) => return Ok(r),
                Err(e) => e,
            };
            self.history.truncate(at);
            if stop.on() {
                return Err(STOPPED.into());
            }
            // Nicht jedes Modell nimmt Bilder an, auch wenn der Dienst es zusagt.
            let low = e.text.to_lowercase();
            let picky = matches!(e.code, Some(400 | 404 | 415 | 422)) && ["image", "vision", "multimodal", "modalit"].iter().any(|w| low.contains(w));
            if (picky || (tries == 1 && e.passing() && e.code != Some(429))) && self.drop_pictures() {
                say(Event::Note(t("Das Modell kommt mit der Ansicht nicht zurecht, es geht ohne Bild weiter.", "The model cannot handle the view, continuing without the picture.").into()));
                tries += 1;
                continue;
            }
            let Some(pause) = PAUSES.get(tries).filter(|_| e.passing()) else { return Err(e.text) };
            tries += 1;
            say(Event::Note(format!("{} ({tries}/{})", t("Der Dienst hat nicht brauchbar geantwortet, neuer Versuch …", "The service gave no usable answer, trying again…"), PAUSES.len())));
            for _ in 0..e.wait.unwrap_or(0).max(*pause) * 10 {
                if stop.on() {
                    return Err(STOPPED.into());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    /// Ersetzt Bilder im Verlauf durch einen Hinweis. Meldet, ob welche da waren.
    fn drop_pictures(&mut self) -> bool {
        fn clean(v: &mut Value, note: &str) -> bool {
            match v {
                Value::Array(a) => a.iter_mut().fold(false, |h, x| clean(x, note) | h),
                Value::Object(o) => {
                    let kind = o.get("type").and_then(|k| k.as_str()).unwrap_or_default();
                    let text = match kind {
                        "image_url" | "image" => "text",
                        "input_image" => "input_text",
                        _ => return o.values_mut().fold(false, |h, x| clean(x, note) | h),
                    };
                    *v = json!({"type": text, "text": note});
                    true
                }
                _ => false,
            }
        }
        self.history.iter_mut().fold(false, |h, m| clean(m, "[Picture left out, this model cannot see it. Rely on describe_image and describe_model.]") | h)
    }
    fn request(&self, stop: &Stop) -> Result<Value, Fail> {
        let l = &self.link;
        let (path, body) = match l.who.wire() {
            Wire::Messages => ("messages", json!({"model": l.model, "max_tokens": 16000, "system": self.system(), "messages": self.history, "tools": self.tools, "cache_control": {"type": "ephemeral"}})),
            Wire::Responses => ("responses", json!({"model": l.model, "instructions": self.system(), "input": self.history, "tools": self.tools, "store": false, "include": ["reasoning.encrypted_content"]})),
            Wire::Chat => {
                let mut m = vec![json!({"role": "system", "content": self.system()})];
                m.extend(self.history.iter().cloned());
                ("chat/completions", json!({"model": l.model, "messages": m, "tools": self.tools}))
            }
        };
        send(format!("{}/{path}", l.chat_url()), l.headers(), Some(body), stop)
    }
    /// Nimmt die Antwort in den Verlauf auf und liest Text und Werkzeugaufrufe heraus.
    fn read(&mut self, v: Value) -> Result<(String, Vec<Want>), Fail> {
        let args = |s: &Value| match s {
            Value::String(s) if s.trim().is_empty() => Ok(json!({})),
            Value::String(s) => serde_json::from_str(s).map_err(|e| format!("Invalid JSON in arguments: {e}")),
            Value::Null => Ok(json!({})),
            v => Ok(v.clone()),
        };
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let cut = || t("Die Antwort war zu lang und wurde abgeschnitten.", "The response was too long and was cut off.").to_string();
        let no = || t("Das Modell hat diese Aufgabe abgelehnt.", "The model declined this task.").to_string();
        let (mut said, mut wants) = (String::new(), vec![]);
        match self.link.who.wire() {
            Wire::Messages => {
                match v["stop_reason"].as_str() {
                    Some("refusal") => return Err(no().into()),
                    Some("max_tokens" | "model_context_window_exceeded") => return Err(cut().into()),
                    _ => {}
                }
                for b in v["content"].as_array().into_iter().flatten() {
                    match b["type"].as_str() {
                        Some("text") => said += b["text"].as_str().unwrap_or_default(),
                        Some("tool_use") if v["stop_reason"] == "tool_use" => wants.push(Want { id: text(&b["id"]), name: text(&b["name"]), args: args(&b["input"]) }),
                        _ => {}
                    }
                }
                self.history.push(json!({"role": "assistant", "content": v["content"]}));
            }
            Wire::Responses => {
                if v["status"] == "failed" {
                    return Err(text(&v["error"]["message"]).into());
                }
                if v["status"] == "incomplete" {
                    return Err(cut().into());
                }
                for o in v["output"].as_array().into_iter().flatten() {
                    match o["type"].as_str() {
                        Some("message") => {
                            for c in o["content"].as_array().into_iter().flatten() {
                                said += c["text"].as_str().or(c["refusal"].as_str()).unwrap_or_default();
                            }
                        }
                        Some("function_call") => wants.push(Want { id: text(&o["call_id"]), name: text(&o["name"]), args: args(&o["arguments"]) }),
                        _ => {}
                    }
                    self.history.push(o.clone());
                }
            }
            Wire::Chat => {
                let c = &v["choices"][0];
                let m = &c["message"];
                if let Some(f) = Fail::inside(&v) {
                    return Err(f);
                }
                if !m.is_object() {
                    let raw: String = v.to_string().chars().take(200).collect();
                    return Err(Fail::unread(format!("{} {raw}", t("Die Antwort war nicht lesbar.", "The response could not be read."))));
                }
                if c["finish_reason"] == "length" {
                    return Err(cut().into());
                }
                // Der Text kommt als Zeichenkette oder in Stücken.
                said = m["content"].as_array().map_or_else(|| text(&m["content"]), |a| a.iter().filter_map(|p| p["text"].as_str()).collect());
                let mut m = m.clone();
                // Hinter einem Vermittler antwortet jedes Mal ein anderes Modell, fremde Überlegungen stören es.
                if let Some(o) = m.as_object_mut().filter(|_| self.link.who == Provider::OpenRouter && self.link.model.starts_with("openrouter/")) {
                    o.retain(|k, _| !k.starts_with("reasoning"));
                }
                for (i, w) in m["tool_calls"].as_array_mut().into_iter().flatten().enumerate() {
                    // Manche lokalen Server lassen die Nummer weg.
                    if w["id"].as_str().is_none_or(str::is_empty) {
                        w["id"] = format!("call_{}_{i}", self.history.len()).into();
                    }
                    let f = &w["function"];
                    wants.push(Want { id: text(&w["id"]), name: text(&f["name"]), args: args(&f["arguments"]) });
                }
                m["role"] = "assistant".into();
                self.history.push(m);
            }
        }
        // Denkende Modelle schreiben ihre Überlegungen manchmal mit in den Text.
        if let (Some(a), Some(b)) = (said.find("<think>"), said.find("</think>")) {
            if a < b {
                said.replace_range(a..b + 8, "");
            }
        }
        if said.trim().is_empty() && wants.is_empty() {
            return Err(Fail::unread(t("Das Modell hat nichts geantwortet.", "The model did not answer.").into()));
        }
        Ok((said, wants))
    }
    fn reply(&mut self, done: Vec<(String, Res<Out>)>) {
        let data = |b: &[u8]| format!("data:image/png;base64,{}", base64(b));
        match self.link.who.wire() {
            Wire::Messages => {
                let c: Vec<Value> = done
                    .iter()
                    .map(|(id, r)| {
                        let inner = match r {
                            Ok(Out::Image(b)) => json!([{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": base64(b)}}]),
                            Ok(Out::Json(v)) => json!(v.to_string()),
                            Err(e) => json!(e),
                        };
                        json!({"type": "tool_result", "tool_use_id": id, "content": inner, "is_error": r.is_err()})
                    })
                    .collect();
                self.history.push(json!({"role": "user", "content": c}));
            }
            Wire::Responses => {
                for (id, r) in &done {
                    let out = match r {
                        Ok(Out::Image(b)) => json!([{"type": "input_image", "image_url": data(b)}]),
                        Ok(Out::Json(v)) => json!(v.to_string()),
                        Err(e) => json!(format!("Error: {e}")),
                    };
                    self.history.push(json!({"type": "function_call_output", "call_id": id, "output": out}));
                }
            }
            Wire::Chat => {
                let mut pics = vec![];
                for (id, r) in &done {
                    let out = match r {
                        Ok(Out::Image(b)) => {
                            pics.push(json!({"type": "image_url", "image_url": {"url": data(b)}}));
                            "The picture follows in the next message.".into()
                        }
                        Ok(Out::Json(v)) => v.to_string(),
                        Err(e) => format!("Error: {e}"),
                    };
                    self.history.push(json!({"role": "tool", "tool_call_id": id, "content": out}));
                }
                // In diesem Format dürfen Werkzeuge nur Text liefern.
                if !pics.is_empty() {
                    pics.insert(0, json!({"type": "text", "text": "Result of the view:"}));
                    self.history.push(json!({"role": "user", "content": pics}));
                }
            }
        }
    }
}
/// Angaben eines Aufrufs in einer Zeile.
fn short(v: &Value) -> String {
    let parts = v.as_object().into_iter().flatten().filter(|(k, _)| *k != "document" && *k != "model").map(|(k, v)| format!("{k}={}", v.as_str().map_or_else(|| v.to_string(), Into::into)));
    let s = parts.collect::<Vec<_>>().join("  ");
    if s.chars().count() > 160 { s.chars().take(160).chain(['…']).collect() } else { s }
}

/// Auftrag an einen Bildgenerator.
pub struct Job {
    pub link: Link,
    pub prompt: String,
    /// Seitenlängen, die der Dienst zurückgeben soll.
    pub size: (u32, u32),
    /// Vorlage als PNG, dazu die Maske als PNG: weiß wird ersetzt.
    pub image: Option<Vec<u8>>,
    pub mask: Option<Vec<u8>>,
    /// Dieselbe Maske, bei der die zu ersetzenden Stellen durchsichtig sind.
    pub hole: Option<Vec<u8>>,
    /// Wie weit sich ein lokales Modell von der Vorlage entfernen darf.
    pub strength: f32,
}
impl Job {
    /// Lässt das Bild erzeugen und gibt die Bilddatei zurück.
    pub fn run(&self, stop: &Stop) -> Res<Vec<u8>> {
        let l = &self.link;
        let (w, h) = self.size;
        let data = |b: &[u8]| format!("data:image/png;base64,{}", base64(b));
        // Dienste ohne eigenes Feld für Masken bekommen sie als zweites Bild.
        let told = match (&self.image, &self.mask) {
            (Some(_), Some(_)) => format!("The second picture is a mask for the first one. Change only the white area and keep everything else exactly as it is. In the white area show: {}", self.prompt),
            (Some(_), None) => format!("Edit this picture and keep its framing: {}", self.prompt),
            _ => self.prompt.clone(),
        };
        let pics: Vec<&Vec<u8>> = self.image.iter().chain(self.mask.iter()).collect();
        let v = match l.who {
            Provider::Diffusion => {
                let mut b = json!({"prompt": self.prompt, "width": w, "height": h, "steps": 25});
                if !l.model.is_empty() {
                    b["override_settings"] = json!({"sd_model_checkpoint": l.model});
                }
                if let Some(i) = &self.image {
                    b["init_images"] = json!([base64(i)]);
                    b["denoising_strength"] = json!(self.strength);
                }
                if let Some(m) = &self.mask {
                    b["mask"] = json!(base64(m));
                    b["inpainting_mask_invert"] = json!(0);
                    b["inpainting_fill"] = json!(1);
                }
                http(format!("{}/sdapi/v1/{}", l.url, if self.image.is_some() { "img2img" } else { "txt2img" }), l.headers(), Some(b), stop)?
            }
            Provider::Gemini => {
                let mut parts = vec![json!({"text": told})];
                parts.extend(pics.iter().map(|b| json!({"inlineData": {"mimeType": "image/png", "data": base64(b)}})));
                let ratio = if w == h { "1:1" } else if w > h { "3:2" } else { "2:3" };
                let b = json!({"contents": [{"role": "user", "parts": parts}], "generationConfig": {"responseModalities": ["TEXT", "IMAGE"], "imageConfig": {"aspectRatio": ratio}}});
                http(format!("{}/models/{}:generateContent", l.url, l.model), vec![("x-goog-api-key", l.key.clone())], Some(b), stop)?
            }
            Provider::OpenRouter => {
                let mut b = json!({"model": l.model, "prompt": told, "output_format": "png", "aspect_ratio": if w == h { "1:1" } else if w > h { "3:2" } else { "2:3" }});
                if !pics.is_empty() {
                    b["input_references"] = pics.iter().map(|p| json!({"type": "image_url", "image_url": {"url": data(p)}})).collect();
                }
                http(format!("{}/images", l.url), l.headers(), Some(b), stop)?
            }
            _ => {
                let mut b = json!({"model": l.model, "prompt": self.prompt, "size": format!("{w}x{h}"), "output_format": "png"});
                if let Some(i) = &self.image {
                    b["images"] = json!([{"image_url": data(i)}]);
                    if let Some(m) = &self.hole {
                        b["mask"] = json!({"image_url": data(m)});
                    }
                }
                http(format!("{}/images/{}", l.url, if self.image.is_some() { "edits" } else { "generations" }), l.headers(), Some(b), stop)?
            }
        };
        let found = v["images"][0]
            .as_str()
            .or(v["data"][0]["b64_json"].as_str())
            .or_else(|| v["candidates"][0]["content"]["parts"].as_array()?.iter().filter(|p| p["thought"] != true).find_map(|p| p["inlineData"]["data"].as_str().or(p["inline_data"]["data"].as_str())));
        found.and_then(mcp::unbase64).ok_or_else(|| {
            // Statt eines Bildes kommt manchmal eine Begründung.
            let why = v["candidates"][0]["content"]["parts"].as_array().and_then(|p| p.iter().find_map(|p| p["text"].as_str())).unwrap_or_default();
            format!("{} {}", t("Der Dienst hat kein Bild geliefert.", "The service did not return an image."), why.chars().take(200).collect::<String>()).trim().into()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_text_and_drops_thoughts() {
        let l = Link { who: Provider::Ollama, url: String::new(), key: String::new(), model: "m".into(), sees: true };
        let mut k = Talk::new(l);
        let (s, w) = k.read(json!({"choices": [{"message": {"content": "<think>hm</think>Fertig", "tool_calls": [{"function": {"name": "undo", "arguments": "{\"document\":1}"}}, {"id": "x", "function": {"name": "undo", "arguments": "{"}}]}}]})).unwrap();
        assert_eq!((s.as_str(), w.len()), ("Fertig", 2));
        assert_eq!(w[0].args, Ok(json!({"document": 1})));
        assert!(!w[0].id.is_empty() && w[1].args.is_err());
        assert_eq!(k.history[0]["tool_calls"][0]["id"], w[0].id.as_str());
    }
    #[test]
    fn base64_goes_both_ways() {
        for n in 0..20u8 {
            let d: Vec<u8> = (0..n).map(|i| i.wrapping_mul(91)).collect();
            assert_eq!(mcp::unbase64(&base64(&d)), Some(d));
        }
        assert_eq!(mcp::unbase64("a*"), None);
    }
}
