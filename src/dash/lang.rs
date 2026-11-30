//! Sound languages of a stream: matching a manifest's tags ("mal", "en-US") with the profile's two-letter
//! choice ("ml"), and the viewer's choice in the player's Audio list.
use super::mpd::Rep;
use std::sync::Mutex;

/// The viewer's choice in the player's Audio list for a stream with several sound languages ("" = the profile's).
static AUDIO: Mutex<String> = Mutex::new(String::new());

pub fn set_audio(lang: &str) {
    if let Ok(mut a) = AUDIO.lock() {
        *a = lang.to_string();
    }
}

pub fn audio() -> String {
    AUDIO.lock().map(|a| a.clone()).unwrap_or_default()
}

/// The three-letter codes (bibliographic and terminology forms) and old two-letter ones manifests use, for every
/// language the app names (`prefs::LANGS`), with the two-letter code each means.
const OTHER: [(&str, &str); 67] = [
    ("eng", "en"), ("spa", "es"), ("fre", "fr"), ("fra", "fr"), ("ger", "de"), ("deu", "de"), ("ita", "it"), ("por", "pt"), ("dut", "nl"), ("nld", "nl"),
    ("swe", "sv"), ("dan", "da"), ("nor", "no"), ("nob", "no"), ("nno", "no"), ("nb", "no"), ("nn", "no"), ("fin", "fi"), ("ice", "is"), ("isl", "is"),
    ("pol", "pl"), ("cze", "cs"), ("ces", "cs"), ("slo", "sk"), ("slk", "sk"), ("hun", "hu"), ("rum", "ro"), ("ron", "ro"), ("bul", "bg"), ("gre", "el"),
    ("ell", "el"), ("hrv", "hr"), ("srp", "sr"), ("slv", "sl"), ("est", "et"), ("lav", "lv"), ("lit", "lt"), ("rus", "ru"), ("ukr", "uk"), ("tur", "tr"),
    ("ara", "ar"), ("heb", "he"), ("iw", "he"), ("per", "fa"), ("fas", "fa"), ("hin", "hi"), ("tam", "ta"), ("tel", "te"), ("mal", "ml"), ("kan", "kn"),
    ("ben", "bn"), ("mar", "mr"), ("guj", "gu"), ("pan", "pa"), ("urd", "ur"), ("chi", "zh"), ("zho", "zh"), ("jpn", "ja"), ("kor", "ko"), ("tha", "th"),
    ("vie", "vi"), ("ind", "id"), ("in", "id"), ("may", "ms"), ("msa", "ms"), ("tgl", "tl"), ("swa", "sw"),
];

/// A language tag ("mal", "en-US", "ml") as its two-letter code ("ml"), as far as it is known; else the tag's
/// first part in lower case.
pub fn two_letter(tag: &str) -> String {
    let s = tag.trim().to_lowercase();
    let base = s.split(['-', '_']).next().unwrap_or("");
    let base = if base == "fil" { "tl" } else { base };
    OTHER.iter().find(|(other, _)| *other == base).map_or(base.to_string(), |(_, two)| two.to_string())
}

/// Whether a stream's language tag is the language `want`: two- and three-letter codes alike, a region aside
/// ("pt-BR" is "pt"). No prefix match: "est" is not "es".
pub fn same_lang(tag: &str, want: &str) -> bool {
    !want.trim().is_empty() && two_letter(tag) == two_letter(want)
}

/// The languages these sound streams offer, each once, in their order.
pub fn offered(reps: &[Rep]) -> Vec<String> {
    let mut langs: Vec<String> = Vec::new();
    for r in reps {
        if !r.lang.is_empty() && !langs.iter().any(|l| same_lang(l, &r.lang)) {
            langs.push(r.lang.clone());
        }
    }
    langs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_language_matches_its_three_letter_tags() {
        for (name, two) in crate::prefs::LANGS {
            assert_eq!(two_letter(two), two, "{name}");
            assert!(OTHER.iter().any(|(_, t)| *t == two) || two == "tl", "{name} has no three-letter code");
        }
        assert!(same_lang("mal", "ml"));
        assert!(same_lang("eng", "en"));
        assert!(same_lang("en-US", "en"));
        assert!(same_lang("pt-BR", "pt"));
        assert!(same_lang("nld", "nl"));
        assert!(same_lang("fil", "tl"));
        assert!(same_lang("ml", "mal"));
        assert!(!same_lang("hin", "ml"));
        assert!(!same_lang("mal", ""));
        assert!(!same_lang("est", "es"));
        assert!(!same_lang("swe", "sw"));
        assert!(!same_lang("fil", "fi"));
        assert!(!same_lang("slk", "sl"));
    }
}
