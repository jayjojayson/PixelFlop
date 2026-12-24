//! Zweisprachige Oberfläche. Beide Texte stehen direkt an der Verwendungsstelle.

use std::sync::atomic::{AtomicBool, Ordering};

static GERMAN: AtomicBool = AtomicBool::new(true);

pub fn de() -> bool {
    GERMAN.load(Ordering::Relaxed)
}
pub fn set_german(v: bool) {
    GERMAN.store(v, Ordering::Relaxed);
}
pub fn t(german: &'static str, english: &'static str) -> &'static str {
    if de() { german } else { english }
}
pub fn system_is_german() -> bool {
    sys_locale::get_locale().is_none_or(|l| l.to_lowercase().starts_with("de"))
}
