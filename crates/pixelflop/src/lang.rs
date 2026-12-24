//! Sprachen der Oberfläche.
//!
//! Deutsch und Englisch stehen direkt an der Verwendungsstelle: `t("Datei", "File")`.
//! Weitere Sprachen liegen als JSON-Dateien in `i18n/`. Der Schlüssel ist der englische Text;
//! braucht dasselbe englische Wort je nach Stelle verschiedene Übersetzungen, geht der Schlüssel
//! `"Englisch|Deutsch"` vor. Fehlt ein Eintrag, erscheint Englisch.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    De,
    En,
    Fr,
    Es,
}
impl Lang {
    pub const ALL: [Lang; 4] = [Lang::De, Lang::En, Lang::Fr, Lang::Es];
    /// Jede Sprache heißt in der Auswahl so, wie sie sich selbst nennt.
    pub fn name(self) -> &'static str {
        match self {
            Lang::De => "Deutsch",
            Lang::En => "English",
            Lang::Fr => "Français",
            Lang::Es => "Español",
        }
    }
    /// Sprache des Systems; Englisch, wenn es sie hier nicht gibt.
    pub fn system() -> Lang {
        let l = sys_locale::get_locale().unwrap_or_default().to_lowercase();
        match l.get(..2) {
            Some("de") => Lang::De,
            Some("fr") => Lang::Fr,
            Some("es") => Lang::Es,
            _ => Lang::En,
        }
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn lang() -> Lang {
    Lang::ALL[LANG.load(Ordering::Relaxed) as usize]
}
pub fn set_lang(l: Lang) {
    LANG.store(l as u8, Ordering::Relaxed);
}
pub fn de() -> bool {
    lang() == Lang::De
}

type Table = HashMap<String, String>;
pub fn table(l: Lang) -> Option<&'static Table> {
    static FR: OnceLock<Table> = OnceLock::new();
    static ES: OnceLock<Table> = OnceLock::new();
    let read = |s: &str| serde_json::from_str(s).unwrap_or_default();
    match l {
        Lang::Fr => Some(FR.get_or_init(|| read(include_str!("../i18n/fr.json")))),
        Lang::Es => Some(ES.get_or_init(|| read(include_str!("../i18n/es.json")))),
        _ => None,
    }
}

pub fn t(german: &'static str, english: &'static str) -> &'static str {
    match lang() {
        Lang::De => german,
        Lang::En => english,
        l => table(l).and_then(|m| m.get(&format!("{english}|{german}")).or_else(|| m.get(english))).map_or(english, |s| s.as_str()),
    }
}
/// Übersetzt Namen aus dem Kern, die dort nur deutsch und englisch vorliegen.
pub fn loc(s: &str) -> &str {
    table(lang()).and_then(|m| m.get(s)).map_or(s, |s| s.as_str())
}
/// Wie `loc`, auch für Meldungen mit eingesetztem Text: `"File error: {}"`.
pub fn msg(s: String) -> String {
    let Some(m) = table(lang()) else { return s };
    if let Some(v) = m.get(&s) {
        return v.clone();
    }
    m.iter()
        .filter_map(|(k, v)| {
            let (a, b) = k.split_once("{}")?;
            let inner = s.strip_prefix(a)?.strip_suffix(b)?;
            Some((k.len(), v.replacen("{}", loc(inner), 1)))
        })
        .max_by_key(|f| f.0)
        .map_or(s, |f| f.1)
}
