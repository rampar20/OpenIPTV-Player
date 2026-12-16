//! Audio languages (#113): English plays whenever a title has it, and a title with more than one
//! language offers them on its details page.
//!
//! Panels cannot be trusted to say which languages a title has. One panel's `country` field looks like
//! a list of languages ("русский, English"), but that film's file had English audio only and no
//! Russian at all, and each episode's info names only its first audio track. So a title offers
//! the languages the player found in it when it last played (`settings::TitleAudio`).

/// What plays when the viewer has chosen nothing, and when the chosen language is missing.
pub const PREFERRED: &str = "en";

struct Language {
    /// ISO 639-1 where there is one, as players report them.
    code: &'static str,
    /// The language's own name, as the drop-down shows it.
    label: &'static str,
    /// Other ways panels and files write it: ISO 639-2 codes, English and native names.
    names: &'static [&'static str],
}

const LANGUAGES: &[Language] = &[
    Language { code: "en", label: "English", names: &["eng", "english", "anglais", "inglés", "ingles"] },
    Language { code: "fr", label: "Français", names: &["fra", "fre", "french", "francais", "francés"] },
    Language { code: "es", label: "Español", names: &["spa", "spanish", "espanol", "castellano", "castilian", "latino", "espagnol"] },
    Language { code: "de", label: "Deutsch", names: &["deu", "ger", "german", "allemand"] },
    Language { code: "it", label: "Italiano", names: &["ita", "italian"] },
    Language { code: "pt", label: "Português", names: &["por", "portuguese", "portugues", "brazilian"] },
    Language { code: "nl", label: "Nederlands", names: &["nld", "dut", "dutch", "flemish", "vlaams"] },
    Language { code: "sv", label: "Svenska", names: &["swe", "swedish"] },
    Language { code: "no", label: "Norsk", names: &["nor", "nob", "nno", "norwegian", "bokmål", "nb", "nn"] },
    Language { code: "da", label: "Dansk", names: &["dan", "danish"] },
    Language { code: "fi", label: "Suomi", names: &["fin", "finnish"] },
    Language { code: "is", label: "Íslenska", names: &["isl", "ice", "icelandic"] },
    Language { code: "pl", label: "Polski", names: &["pol", "polish"] },
    Language { code: "cs", label: "Čeština", names: &["ces", "cze", "czech"] },
    Language { code: "sk", label: "Slovenčina", names: &["slk", "slo", "slovak"] },
    Language { code: "hu", label: "Magyar", names: &["hun", "hungarian"] },
    Language { code: "ro", label: "Română", names: &["ron", "rum", "romanian"] },
    Language { code: "bg", label: "Български", names: &["bul", "bulgarian"] },
    Language { code: "hr", label: "Hrvatski", names: &["hrv", "croatian"] },
    Language { code: "sr", label: "Српски", names: &["srp", "serbian", "srpski"] },
    Language { code: "sl", label: "Slovenščina", names: &["slv", "slovenian", "slovene"] },
    Language { code: "el", label: "Ελληνικά", names: &["ell", "gre", "greek"] },
    Language { code: "ru", label: "Русский", names: &["rus", "russian"] },
    Language { code: "uk", label: "Українська", names: &["ukr", "ukrainian"] },
    Language { code: "tr", label: "Türkçe", names: &["tur", "turkish", "turkce"] },
    Language { code: "ar", label: "العربية", names: &["ara", "arabic"] },
    Language { code: "he", label: "עברית", names: &["heb", "hebrew", "iw"] },
    Language { code: "fa", label: "فارسی", names: &["fas", "per", "persian", "farsi"] },
    Language { code: "ur", label: "اردو", names: &["urd", "urdu"] },
    Language { code: "hi", label: "हिन्दी", names: &["hin", "hindi"] },
    Language { code: "bn", label: "বাংলা", names: &["ben", "bengali", "bangla"] },
    Language { code: "pa", label: "ਪੰਜਾਬੀ", names: &["pan", "punjabi"] },
    Language { code: "ta", label: "தமிழ்", names: &["tam", "tamil"] },
    Language { code: "te", label: "తెలుగు", names: &["tel", "telugu"] },
    Language { code: "ml", label: "മലയാളം", names: &["mal", "malayalam"] },
    Language { code: "kn", label: "ಕನ್ನಡ", names: &["kan", "kannada"] },
    Language { code: "mr", label: "मराठी", names: &["mar", "marathi"] },
    Language { code: "th", label: "ไทย", names: &["tha", "thai"] },
    Language { code: "vi", label: "Tiếng Việt", names: &["vie", "vietnamese"] },
    Language { code: "id", label: "Bahasa Indonesia", names: &["ind", "indonesian"] },
    Language { code: "ms", label: "Bahasa Melayu", names: &["msa", "may", "malay"] },
    Language { code: "tl", label: "Filipino", names: &["tgl", "fil", "tagalog"] },
    Language { code: "ja", label: "日本語", names: &["jpn", "japanese"] },
    Language { code: "ko", label: "한국어", names: &["kor", "korean"] },
    Language { code: "zh", label: "中文", names: &["zho", "chi", "cmn", "chinese", "mandarin", "汉语", "漢語", "普通话", "普通話", "国语", "國語", "华语"] },
    Language { code: "yue", label: "粵語", names: &["cantonese", "粤语", "廣東話", "广东话"] },
];

fn find(name: &str) -> Option<&'static Language> {
    // "Telugu (India)", "English [Original]", "en-US", "pt_BR": the language is the first part.
    let name = name.split(['(', '[']).next().unwrap_or(name).trim();
    let lower = name.to_lowercase();
    let short = lower.split(['-', '_']).next().unwrap_or(&lower).trim();
    LANGUAGES.iter().find(|language| {
        [lower.as_str(), short].iter().any(|candidate| {
            language.code == *candidate || language.label.to_lowercase() == *candidate || language.names.contains(candidate)
        })
    })
}

/// The language this name or code means, as its code, or None for anything else ("und", a country).
pub fn code_of(name: &str) -> Option<&'static str> {
    find(name).map(|language| language.code)
}

/// A language's own name for the drop-down, or its code in capitals when it is not known here.
pub fn label_of(code: &str) -> String {
    find(code).map(|language| language.label.to_string()).unwrap_or_else(|| code.to_uppercase())
}

/// Known languages once each, English first, then in the order given. Unknown names are dropped.
pub fn ordered<I: IntoIterator<Item = S>, S: AsRef<str>>(names: I) -> Vec<String> {
    let mut codes: Vec<String> = Vec::new();
    for name in names {
        if let Some(code) = code_of(name.as_ref()) {
            if !codes.iter().any(|known| known == code) {
                codes.push(code.to_string());
            }
        }
    }
    if let Some(at) = codes.iter().position(|code| code == PREFERRED) {
        let english = codes.remove(at);
        codes.insert(0, english);
    }
    codes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_codes_and_file_titles_are_known() {
        for (name, code) in [("eng", "en"), ("en-US", "en"), ("ukr", "uk"), ("tur", "tr"), ("por", "pt"), ("pt_BR", "pt"), ("Telugu (India)", "te"), ("fre", "fr"), ("ENGLISH", "en")] {
            assert_eq!(code_of(name), Some(code), "{name}");
        }
        assert_eq!(code_of("und"), None);
        assert_eq!(label_of("ja"), "日本語");
        assert_eq!(label_of("xx"), "XX");
    }

    #[test]
    fn english_comes_first_and_each_language_once() {
        assert_eq!(ordered(["ukr", "eng", "uk", "und", "fr"]), ["en", "uk", "fr"]);
    }
}
