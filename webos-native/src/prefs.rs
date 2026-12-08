//! The viewer's settings: the same document the web player keeps for a profile
//! (`{v: {key: value}, t: {key: stamp}}`, the newest stamp wins key by key), so
//! a language or a seek step chosen on a phone is the one in force here, and a
//! change made here reaches the other devices.
use crate::account;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

pub type Shared = Arc<Mutex<Value>>;

/// The languages the settings offer, as the web player lists them.
pub const LANGS: [(&str, &str); 50] = [
    ("English", "en"), ("Spanish", "es"), ("French", "fr"), ("German", "de"), ("Italian", "it"), ("Portuguese", "pt"), ("Dutch", "nl"), ("Swedish", "sv"), ("Danish", "da"), ("Norwegian", "no"),
    ("Finnish", "fi"), ("Icelandic", "is"), ("Polish", "pl"), ("Czech", "cs"), ("Slovak", "sk"), ("Hungarian", "hu"), ("Romanian", "ro"), ("Bulgarian", "bg"), ("Greek", "el"), ("Croatian", "hr"),
    ("Serbian", "sr"), ("Slovenian", "sl"), ("Estonian", "et"), ("Latvian", "lv"), ("Lithuanian", "lt"), ("Russian", "ru"), ("Ukrainian", "uk"), ("Turkish", "tr"), ("Arabic", "ar"), ("Hebrew", "he"),
    ("Persian", "fa"), ("Hindi", "hi"), ("Tamil", "ta"), ("Telugu", "te"), ("Malayalam", "ml"), ("Kannada", "kn"), ("Bengali", "bn"), ("Marathi", "mr"), ("Gujarati", "gu"), ("Punjabi", "pa"),
    ("Urdu", "ur"), ("Chinese", "zh"), ("Japanese", "ja"), ("Korean", "ko"), ("Thai", "th"), ("Vietnamese", "vi"), ("Indonesian", "id"), ("Malay", "ms"), ("Filipino", "tl"), ("Swahili", "sw"),
];

fn file() -> std::path::PathBuf {
    account::data_dir().join(format!("prefs_{}.json", account::viewer().0))
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

/// This profile's settings as this device last had them.
pub fn load() -> Value {
    std::fs::read(file()).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(|v| v["v"].is_object()).unwrap_or_else(|| json!({ "v": {}, "t": {} }))
}

fn store(doc: &Value) {
    // A read-only run changes settings for itself alone: kept here they would reach the account later.
    if account::read_only() {
        return;
    }
    let _ = std::fs::create_dir_all(account::data_dir());
    let _ = std::fs::write(file(), doc.to_string());
}

/// Takes from `theirs` every key whose stamp is newer than ours (a stamp with
/// no value is "back to the default"). True when something changed.
pub fn merge(mine: &mut Value, theirs: &Value) -> bool {
    if !mine["v"].is_object() || !mine["t"].is_object() {
        *mine = json!({ "v": {}, "t": {} });
    }
    let mut changed = false;
    for (k, stamp) in theirs["t"].as_object().into_iter().flatten() {
        let (theirs_at, mine_at) = (stamp.as_f64().unwrap_or(0.0), mine["t"][k].as_f64().unwrap_or(0.0));
        if theirs_at <= mine_at {
            continue;
        }
        mine["t"][k] = stamp.clone();
        match theirs["v"].get(k) {
            Some(v) => mine["v"][k] = v.clone(),
            None => {
                mine["v"].as_object_mut().map(|o| o.remove(k));
            }
        }
        changed = true;
    }
    changed
}

/// The account's copy arrived: what is newer there comes in, and stays on this device.
pub fn arrived(shared: &Shared, text: &str) {
    let (Ok(theirs), Ok(mut mine)) = (serde_json::from_str::<Value>(text), shared.lock()) else { return };
    if merge(&mut mine, &theirs) {
        store(&mine);
    }
}

pub fn get(shared: &Shared, key: &str) -> Value {
    shared.lock().map(|d| d["v"][key].clone()).unwrap_or(Value::Null)
}

pub fn text(shared: &Shared, key: &str) -> String {
    match get(shared, key) {
        Value::String(s) => s,
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// Changes one setting: here at once, in the account in the background (its
/// document is read again first; if it cannot be read nothing is written there).
pub fn set(agent: &ureq::Agent, shared: &Shared, key: &str, value: Value) {
    let stamp = now_ms();
    if let Ok(mut doc) = shared.lock() {
        if !doc["v"].is_object() {
            *doc = json!({ "v": {}, "t": {} });
        }
        doc["v"][key] = value;
        doc["t"][key] = json!(stamp);
        store(&doc);
    }
    let Some(creds) = account::load_creds() else { return };
    let (agent, shared, name) = (agent.clone(), shared.clone(), account::vkey("settings"));
    std::thread::spawn(move || {
        let mut theirs: Value = match account::kv_read(&agent, &creds, &name) {
            Ok(Some(text)) => match serde_json::from_str::<Value>(&text) {
                Ok(v) if v.is_object() => v,
                _ => return crate::log("settings: the account's copy could not be read, nothing written"),
            },
            Ok(None) => json!({ "v": {}, "t": {} }),
            Err(why) => return crate::log(&format!("settings: not synced ({why})")),
        };
        let mine = shared.lock().map(|d| d.clone()).unwrap_or(Value::Null);
        if merge(&mut theirs, &mine) {
            account::kv_put(&agent, &creds, &name, &theirs.to_string());
        }
    });
}

/// Seconds a press of left or right jumps.
pub fn seek_step(p: &Shared) -> i64 {
    match text(p, "seekStep").as_str() {
        "5" => 5,
        "15" => 15,
        "30" => 30,
        _ => 10,
    }
}

/// Seconds the next episode waits before it starts by itself.
pub fn countdown(p: &Shared) -> f32 {
    match text(p, "countdown").as_str() {
        "5" => 5.0,
        "15" => 15.0,
        _ => 8.0,
    }
}

/// How long before the end the next episode is offered, in seconds.
pub fn upnext_at(p: &Shared) -> f64 {
    match text(p, "upnextAt").as_str() {
        "45" => 45.0,
        "60" => 60.0,
        _ => 25.0,
    }
}

/// The next episode starts by itself.
pub fn autoplay(p: &Shared) -> bool {
    get(p, "autoplay") != Value::Bool(false)
}

/// "button", "auto" or "off": what happens at an episode's recap or intro.
pub fn skip_mode(p: &Shared) -> &'static str {
    match text(p, "skip").as_str() {
        "auto" => "auto",
        "off" => "off",
        _ => "button",
    }
}

/// "off", "pref" (when there are subtitles in the preferred language) or "always".
pub fn sub_start(p: &Shared) -> &'static str {
    match text(p, "subStart").as_str() {
        "pref" => "pref",
        "always" => "always",
        _ => "off",
    }
}

/// A language setting ("subLang", "subLang2", "audioLang"): its two-letter code, English when none was chosen.
pub fn lang(p: &Shared, key: &str) -> String {
    Some(text(p, key)).filter(|v| !v.is_empty()).unwrap_or_else(|| "en".to_string())
}

pub fn lang_name(code: &str) -> &'static str {
    LANGS.iter().find(|(_, c)| *c == code).map_or("Device", |(n, _)| n)
}

/// The right-hand time on the scrubber shows the whole length instead of what is left.
pub fn time_total(p: &Shared) -> bool {
    text(p, "timeDisplay") == "total"
}

pub fn pause_board(p: &Shared) -> bool {
    get(p, "pauseBoard") != Value::Bool(false)
}

/// Seconds the controls stay after the last press.
pub fn controls_hide(p: &Shared) -> f32 {
    match text(p, "controlsHide").as_str() {
        "2" => 2.0,
        "6" => 6.0,
        _ => 3.5,
    }
}

pub fn clock(p: &Shared) -> bool {
    get(p, "clock") != Value::Bool(false)
}

/// "over" starts every title from its beginning; anything else goes on from where the viewer stopped.
pub fn resume(p: &Shared) -> bool {
    text(p, "resume") != "over"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared(v: Value) -> Shared {
        Arc::new(Mutex::new(v))
    }

    #[test]
    fn the_newest_stamp_wins_key_by_key() {
        let mut mine = json!({ "v": { "seekStep": "30", "skip": "auto" }, "t": { "seekStep": 10, "skip": 50 } });
        let theirs = json!({ "v": { "seekStep": "5", "skip": "off", "subLang": "ml" }, "t": { "seekStep": 20, "skip": 40, "subLang": 5 } });
        assert!(merge(&mut mine, &theirs));
        assert_eq!(mine["v"], json!({ "seekStep": "5", "skip": "auto", "subLang": "ml" }));
        assert!(!merge(&mut mine, &theirs));
    }

    #[test]
    fn a_stamp_without_a_value_puts_the_default_back() {
        let mut mine = json!({ "v": { "countdown": "15" }, "t": { "countdown": 10 } });
        assert!(merge(&mut mine, &json!({ "v": {}, "t": { "countdown": 30 } })));
        assert!(mine["v"].get("countdown").is_none());
        assert_eq!(countdown(&shared(mine)), 8.0);
    }

    #[test]
    fn settings_read_as_the_web_player_reads_them() {
        let p = shared(json!({ "v": { "seekStep": 30, "autoplay": false, "subStart": "pref", "subLang": "ml", "timeDisplay": "total", "controlsHide": "6" }, "t": {} }));
        assert_eq!((seek_step(&p), autoplay(&p), sub_start(&p), lang(&p, "subLang").as_str()), (30, false, "pref", "ml"));
        assert_eq!((lang(&p, "audioLang").as_str(), time_total(&p), controls_hide(&p), skip_mode(&p)), ("en", true, 6.0, "button"));
        let none = shared(json!({ "v": {}, "t": {} }));
        assert_eq!((seek_step(&none), autoplay(&none), sub_start(&none), upnext_at(&none)), (10, true, "off", 25.0));
        assert_eq!(lang_name("ml"), "Malayalam");
    }
}
