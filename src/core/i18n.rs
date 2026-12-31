//! Two-language UI strings, written side by side at the call site: `t("Türkçe", "English")`.
use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

/// `lang` is "tr", "en" or "auto" (follow Windows).
pub fn set_language(lang: &str) {
    let english = match lang {
        "tr" => false,
        "en" => true,
        _ => !crate::win::system_is_turkish(),
    };
    ENGLISH.store(english, Ordering::Relaxed);
}

pub fn is_turkish() -> bool { !ENGLISH.load(Ordering::Relaxed) }

pub fn t<'a>(tr: &'a str, en: &'a str) -> &'a str {
    if ENGLISH.load(Ordering::Relaxed) { en } else { tr }
}
