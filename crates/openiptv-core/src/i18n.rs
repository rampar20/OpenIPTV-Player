//! The words every app shows, in English, French, or Spanish.
//!
//! Text is written in English in the code, and the English is the key: `tr("Settings")` gives
//! "Paramètres" in French. The translations are in `i18n/fr.json` and `i18n/es.json`, one object
//! from English to the translation, shared by the desktop, Android, Watch, and the hub's admin
//! page. Anything missing there shows in English.
//!
//! A sentence with something put in it is written with `{name}` marks, as
//! `tf!("Playing {title}", title = name)`, so a translation may put them where its grammar wants.
//!
//! So that a longer translation never makes a button or card larger, the apps measure a short
//! label in both languages and shrink the translation's font until it fits the English width
//! (`fits`).

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

/// The languages there are translations for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Language {
    #[default]
    English,
    French,
    Spanish,
}

impl Language {
    pub const ALL: [Language; 3] = [Language::English, Language::French, Language::Spanish];

    /// As settings files and the hub save it.
    pub fn setting(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::French => "French",
            Language::Spanish => "Spanish",
        }
    }

    /// Its own name for itself, as the Language page lists it.
    pub fn native_name(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::French => "Français",
            Language::Spanish => "Español",
        }
    }

    /// Its two-letter code, as for a web page's `lang`.
    pub fn code(self) -> &'static str {
        match self {
            Language::English => "en",
            Language::French => "fr",
            Language::Spanish => "es",
        }
    }

    /// A saved setting, a code, or a native name. Anything else is English.
    pub fn from_setting(text: &str) -> Language {
        let text = text.trim();
        Language::ALL
            .into_iter()
            .find(|language| {
                text.eq_ignore_ascii_case(language.setting()) || text.eq_ignore_ascii_case(language.code()) || text.eq_ignore_ascii_case(language.native_name())
            })
            .unwrap_or_default()
    }

    fn index(self) -> u8 {
        match self {
            Language::English => 0,
            Language::French => 1,
            Language::Spanish => 2,
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// The language this app shows. Set from the settings as they load and change.
pub fn set_language(language: Language) {
    // Core's tests run side by side, and stay in English; `tr_in` tests the others.
    if cfg!(test) {
        return;
    }
    CURRENT.store(language.index(), Ordering::Relaxed);
}

pub fn language() -> Language {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Language::French,
        2 => Language::Spanish,
        _ => Language::English,
    }
}

const FRENCH: &str = include_str!("i18n/fr.json");
const SPANISH: &str = include_str!("i18n/es.json");

/// A language's translations, from English. Empty for English.
pub fn catalog(language: Language) -> &'static HashMap<String, String> {
    static EMPTY: OnceLock<HashMap<String, String>> = OnceLock::new();
    static FR: OnceLock<HashMap<String, String>> = OnceLock::new();
    static ES: OnceLock<HashMap<String, String>> = OnceLock::new();
    let (cell, text) = match language {
        Language::English => return EMPTY.get_or_init(HashMap::new),
        Language::French => (&FR, FRENCH),
        Language::Spanish => (&ES, SPANISH),
    };
    cell.get_or_init(|| {
        let read: HashMap<String, String> = serde_json::from_str(text).unwrap_or_default();
        read.into_iter().filter(|(english, translated)| !english.is_empty() && !translated.is_empty()).collect()
    })
}

/// `english` in the language shown, or as it is when there is no translation.
pub fn tr(english: &str) -> &str {
    tr_in(language(), english)
}

pub fn tr_in(language: Language, english: &str) -> &str {
    if language == Language::English {
        return english;
    }
    catalog(language).get(english).map_or(english, String::as_str)
}

/// Puts each `{name}` mark's value into a sentence.
pub fn fill(template: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut out = template.to_string();
    for (name, value) in values {
        let mark = format!("{{{name}}}");
        if out.contains(&mark) {
            out = out.replace(&mark, &value.to_string());
        }
    }
    out
}

/// A sentence with marks, translated, then filled: `tf!("Playing {title}", title = name)`, or
/// `tf!("Playing {title}", title)` for a variable of that name.
#[macro_export]
macro_rules! tf {
    (@value $name:ident) => { $name };
    (@value $name:ident, $value:expr) => { $value };
    ($template:expr $(, $name:ident $(= $value:expr)?)* $(,)?) => {
        $crate::i18n::fill(
            $crate::i18n::tr($template),
            &[$((stringify!($name), &$crate::tf!(@value $name $(, $value)?) as &dyn ::std::fmt::Display)),*],
        )
    };
}

/// Labels longer than this are sentences, which wrap, so they keep their size.
pub const FIT_LONGEST: usize = 36;
/// The smallest a label's font is made, as a share of its size.
pub const FIT_SMALLEST: f32 = 0.7;
/// How much wider than the English a label sized by its text may be before its font shrinks:
/// a short word such as "Tout" for "All" fits the padding round it.
pub const FIT_SLACK: f32 = 1.08;

/// How much to shrink a translated label's font so it is no wider than the English, given both
/// widths at the same size. 1 for a sentence, or a translation no wider.
pub fn fits(english: &str, english_width: f32, translated_width: f32) -> f32 {
    let room = english_width * FIT_SLACK;
    if english.chars().count() > FIT_LONGEST || translated_width <= room || english_width <= 0.0 {
        return 1.0;
    }
    (room / translated_width).max(FIT_SMALLEST)
}

/// Whether a label in this language may need measuring: it is short and has a longer translation.
pub fn may_need_fitting(english: &str, translated: &str) -> bool {
    english.chars().count() <= FIT_LONGEST && translated.chars().count() > english.chars().count().saturating_sub(2) && english != translated
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_reads_from_what_was_saved() {
        assert_eq!(Language::from_setting("French"), Language::French);
        assert_eq!(Language::from_setting("es"), Language::Spanish);
        assert_eq!(Language::from_setting("Français"), Language::French);
        assert_eq!(Language::from_setting("German"), Language::English);
        assert_eq!(Language::from_setting(""), Language::English);
    }

    #[test]
    fn the_catalogs_read_and_translate() {
        assert!(!catalog(Language::French).is_empty(), "fr.json reads");
        assert!(!catalog(Language::Spanish).is_empty(), "es.json reads");
        assert_eq!(tr_in(Language::French, "Settings"), "Paramètres");
        assert_eq!(tr_in(Language::Spanish, "Settings"), "Ajustes");
        assert_eq!(tr_in(Language::English, "Settings"), "Settings");
        assert_eq!(tr_in(Language::French, "No such words anywhere"), "No such words anywhere");
    }

    /// Every mark in an English sentence is in each translation, so nothing is lost or shown raw.
    #[test]
    fn translations_keep_their_marks() {
        let marks = |text: &str| {
            let mut found: Vec<String> = Vec::new();
            let mut rest = text;
            while let Some(open) = rest.find('{') {
                let Some(close) = rest[open..].find('}') else { break };
                found.push(rest[open..open + close + 1].to_string());
                rest = &rest[open + close + 1..];
            }
            found.sort();
            found
        };
        for language in [Language::French, Language::Spanish] {
            for (english, translated) in catalog(language) {
                assert_eq!(marks(english), marks(translated), "{language:?}: {english} => {translated}");
            }
        }
    }

    #[test]
    fn a_sentence_takes_its_values() {
        let title = "News";
        assert_eq!(tf!("Playing {title}", title), "Playing News");
        assert_eq!(tf!("{n} of {total}", n = 2, total = 5), "2 of 5");
    }

    #[test]
    fn a_long_translation_shrinks_only_a_label() {
        assert_eq!(fits("Play", 40.0, 30.0), 1.0);
        assert_eq!(fits("Play", 40.0, 43.0), 1.0, "a little wider fits the padding");
        assert!((fits("Play", 40.0, 54.0) - 0.8).abs() < 1e-6);
        assert_eq!(fits("Play", 10.0, 100.0), FIT_SMALLEST);
        assert_eq!(fits("This sentence is long enough that it wraps in its box.", 100.0, 200.0), 1.0);
    }
}
