//! Wörterbücher für die Rechtschreibprüfung aus dem Netz. Sie gehören nicht zum Programm: Geladen wird erst auf
//! Wunsch, mit Angabe der Lizenz, und der Lizenztext liegt danach neben dem Wörterbuch.

use crate::app::App;
use crate::lang::t;
use crate::widgets::*;
use eframe::egui::*;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

/// Fester Stand der Sammlung, damit überall dieselben Dateien ankommen.
const BASE: &str = "https://raw.githubusercontent.com/wooorm/dictionaries/8cfea406b505e4d7df52d5a19bce525df98c54ab/dictionaries";
const HOME: &str = "https://github.com/wooorm/dictionaries";
const LIMIT: u64 = 64 << 20;

pub struct Lexicon {
    pub code: &'static str,
    pub name: &'static str,
    pub licence: &'static str,
}
const fn l(code: &'static str, name: &'static str, licence: &'static str) -> Lexicon {
    Lexicon { code, name, licence }
}
/// Sprachen in ihrem eigenen Namen, dazu die Lizenz laut Sammlung.
pub const ALL: [Lexicon; 21] = [
    l("cs", "Čeština", "GPL-2.0"),
    l("da", "Dansk", "GPL-2.0 / LGPL-2.1 / MPL-1.1"),
    l("de", "Deutsch", "GPL-2.0 / GPL-3.0"),
    l("de-AT", "Deutsch (Österreich)", "GPL-2.0 / GPL-3.0"),
    l("de-CH", "Deutsch (Schweiz)", "GPL-2.0 / GPL-3.0"),
    l("en", "English (US)", "MIT, BSD"),
    l("en-GB", "English (UK)", "MIT, BSD"),
    l("es", "Español", "GPL-3.0 / LGPL-3.0 / MPL-1.1"),
    l("fr", "Français", "MPL-2.0"),
    l("it", "Italiano", "GPL-3.0"),
    l("hu", "Magyar", "GPL-2.0 / LGPL-2.1 / MPL-1.1"),
    l("nl", "Nederlands", "BSD-3-Clause / CC-BY-3.0"),
    l("nb", "Norsk bokmål", "GPL-2.0"),
    l("pl", "Polski", "GPL-3.0 / LGPL-3.0 / MPL-2.0"),
    l("pt", "Português (Brasil)", "LGPL-3.0 / MPL-2.0"),
    l("pt-PT", "Português (Portugal)", "GPL-2.0 / LGPL-2.1 / MPL-1.1"),
    l("ro", "Română", "GPL-2.0 / LGPL-2.1 / MPL-1.1"),
    l("sv", "Svenska", "LGPL-3.0"),
    l("tr", "Türkçe", "MIT"),
    l("ru", "Русский", "BSD-3-Clause"),
    l("uk", "Українська", "GPL-3.0"),
];

fn get(url: &str) -> Option<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(300)))
        .user_agent(concat!("PixelFlop/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let r = agent.get(url).call().ok()?;
    let mut v = vec![];
    r.into_body().into_reader().take(LIMIT + 1).read_to_end(&mut v).ok()?;
    (v.len() as u64 <= LIMIT).then_some(v)
}
/// Holt ein Wörterbuch in den Ordner. Erst wenn alle Teile da und lesbar sind, erscheint es dort.
fn fetch(code: &str, dir: &Path, get: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<()> {
    let tmp = dir.join(format!("{code}.neu"));
    std::fs::create_dir_all(&tmp).ok()?;
    let load = || {
        for (from, to) in [("index.aff", "x.aff"), ("index.dic", "x.dic"), ("license", "x.txt")] {
            std::fs::write(tmp.join(to), get(&format!("{BASE}/{code}/{from}"))?).ok()?;
        }
        crate::typeset::read_dictionary(&tmp.join("x.dic"))?;
        for (from, to) in [("x.aff", format!("{code}.aff")), ("x.txt", format!("{code}-LICENSE.txt")), ("x.dic", format!("{code}.dic"))] {
            std::fs::rename(tmp.join(from), dir.join(to)).ok()?;
        }
        Some(())
    };
    let r = load();
    let _ = std::fs::remove_dir_all(&tmp);
    r
}

impl App {
    /// Auswahl der Sprachen zum Herunterladen.
    pub(crate) fn lexicon_ui(&mut self, ui: &mut Ui, first: bool) {
        CollapsingHeader::new(t("Wörterbuch aus dem Internet", "Dictionary from the Internet")).default_open(first).show_unindented(ui, |ui| {
            let id = Id::unique("lexicon");
            let mine = match crate::lang::lang() {
                crate::lang::Lang::De => "de",
                crate::lang::Lang::En => "en",
                crate::lang::Lang::Fr => "fr",
                crate::lang::Lang::Es => "es",
            };
            let mut i: usize = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| ALL.iter().position(|l| l.code == mine).unwrap_or(0));
            ui.horizontal(|ui| {
                let list: Vec<(usize, &str)> = ALL.iter().enumerate().map(|l| (l.0, l.1.name)).collect();
                choice(ui, "lexicon-lang", &mut i, &list, 170.0);
                if ui.add_enabled(!self.typo.spell.fetching, Button::new(t("Herunterladen", "Download"))).clicked() {
                    self.fetch_lexicon(ALL[i].code);
                }
            });
            ui.data_mut(|d| d.insert_temp(id, i));
            hint(ui, &format!("{} {}", t("Lizenz:", "License:"), ALL[i].licence));
            ui.horizontal_wrapped(|ui| {
                hint(ui, t("Kommt von GitHub und bleibt auf diesem Computer.", "Comes from GitHub and stays on this computer."));
                ui.hyperlink_to(t("Quelle", "Source"), HOME);
            });
        });
    }
    fn fetch_lexicon(&mut self, code: &'static str) {
        let Some(dir) = crate::settings::dirs().map(|d| d.data.join("dictionaries")) else { return };
        self.typo.spell.fetching = true;
        self.spawn(t("Lade Wörterbuch", "Loading dictionary"), move || {
            let r = fetch(code, &dir, &get);
            Box::new(move |a: &mut App| {
                let s = &mut a.typo.spell;
                s.fetching = false;
                if r.is_some() {
                    (s.known, s.dict, s.name) = (None, None, code.into());
                } else {
                    a.error(t("Das Wörterbuch ließ sich nicht laden. Besteht eine Internetverbindung?", "The dictionary could not be downloaded. Is there an internet connection?"));
                }
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_complete_dictionaries_arrive() {
        let d = std::env::temp_dir().join(format!("pixelflop-lex-{}", std::process::id()));
        let give = |u: &str| {
            assert!(u.starts_with("https://"));
            Some(if u.ends_with(".aff") { b"SET UTF-8\n".to_vec() } else { "1\nTür\n".into() })
        };
        assert!(fetch("xx", &d, &|u| if u.ends_with("license") { None } else { give(u) }).is_none());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        fetch("xx", &d, &give).unwrap();
        assert!(crate::typeset::read_dictionary(&d.join("xx.dic")).unwrap().check("Tür") && d.join("xx-LICENSE.txt").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
