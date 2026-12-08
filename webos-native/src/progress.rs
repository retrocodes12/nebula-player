//! Where the viewer stopped: the same records the web player keeps, in the
//! account's `progress` document, so a film started on one device goes on from
//! there on another.
use crate::account::{self, Creds};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// Below this many seconds in, it is not worth resuming.
const MIN_POS: f64 = 15.0;
/// Within this many seconds of the end counts as finished.
const END_GAP: f64 = 60.0;
/// So does 90 % in, for anything of a real length (a short clip is not a finished film).
const DONE_FRAC: f64 = 0.9;
const REAL_MIN: f64 = 121.0;

/// What is playing, as the record needs it. For an episode `id` is the episode's
/// ("tt123:1:2") and `name` the show's.
#[derive(Clone, Default)]
pub struct Watch {
    pub kind: String,
    pub id: String,
    pub name: String,
    pub poster: String,
    pub back: String,
}

pub type Shared = Arc<Mutex<Value>>;

pub fn ended(pos: f64, dur: f64) -> bool {
    dur > 0.0 && (pos > dur - END_GAP || (dur >= REAL_MIN && pos >= dur * DONE_FRAC))
}

/// A part-way record worth offering again: started, not finished, not taken off.
pub fn resumable(rec: &Value) -> bool {
    let (pos, dur) = (rec["pos"].as_f64().unwrap_or(0.0), rec["dur"].as_f64().unwrap_or(0.0));
    rec["done"].as_bool() != Some(true) && rec["dismissed"].as_bool() != Some(true) && dur > 0.0 && pos >= MIN_POS && !ended(pos, dur)
}

pub fn key(kind: &str, id: &str) -> String {
    format!("{kind}:{id}")
}

/// The second to go on from, when there is one.
pub fn resume_at(doc: &Value, kind: &str, id: &str) -> Option<f64> {
    let rec = &doc[key(kind, id)];
    resumable(rec).then(|| rec["pos"].as_f64().unwrap_or(0.0))
}

/// The episode of a show the viewer was last on: its id, and whether it was
/// finished (then the one after it is next).
pub fn last_episode(doc: &Value, kind: &str, show: &str) -> Option<(String, bool)> {
    let prefix = format!("{kind}:{show}:");
    doc.as_object()?
        .iter()
        .filter(|(k, rec)| k.starts_with(&prefix) && rec["dismissed"].as_bool() != Some(true) && (rec["done"].as_bool() == Some(true) || resumable(rec)))
        .max_by(|a, b| a.1["at"].as_f64().unwrap_or(0.0).total_cmp(&b.1["at"].as_f64().unwrap_or(0.0)))
        .map(|(k, rec)| (k[kind.len() + 1..].to_string(), rec["done"].as_bool() == Some(true)))
}

/// The record for having watched `w` up to `pos` of `dur` seconds; None when it is too early to keep.
pub fn record(w: &Watch, pos: f64, dur: f64, at_ms: f64) -> Option<Value> {
    if w.id.is_empty() || dur <= 0.0 {
        return None;
    }
    if ended(pos, dur) {
        return Some(json!({ "type": w.kind, "id": w.id, "done": true, "name": w.name, "poster": w.poster, "back": w.back, "addonUrl": "", "at": at_ms }));
    }
    (pos >= MIN_POS).then(|| json!({ "type": w.kind, "id": w.id, "name": w.name, "poster": w.poster, "shape": "poster", "back": w.back, "addonUrl": "", "pos": pos, "dur": dur, "at": at_ms }))
}

/// Puts `rec` into `doc` unless the document already holds a newer record for it.
pub fn merge(doc: &mut Value, k: &str, rec: Value) -> bool {
    if !doc.is_object() {
        *doc = json!({});
    }
    if doc[k]["at"].as_f64().unwrap_or(0.0) > rec["at"].as_f64().unwrap_or(0.0) {
        return false;
    }
    doc[k] = rec;
    true
}

pub fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

/// Notes where the viewer is (see `put`).
pub fn note(agent: &ureq::Agent, shared: &Shared, w: &Watch, pos: f64, dur: f64) {
    let Some(rec) = record(w, pos, dur, now_ms()) else { return };
    put(agent, shared, "progress", key(&w.kind, &w.id), rec);
}

/// Ticks a title or an episode off by hand: the same {done} record playing it to the end leaves, so the episode ticks,
/// the show's cursor moves on and Continue Watching drops it. `hand` marks one never played here (the web player's
/// markWatched): ticking off what the viewer is part-way through keeps it a real watch.
pub fn watched_record(doc: &Value, kind: &str, id: &str, at_ms: f64) -> Value {
    let had = &doc[key(kind, id)];
    let real = had.is_object() && had["dismissed"].as_bool() != Some(true) && (had["done"].as_bool() == Some(true) || (had["pos"].as_f64().unwrap_or(0.0) > 0.0 && had["dur"].as_f64().unwrap_or(0.0) > 0.0));
    if real {
        json!({ "type": kind, "id": id, "done": true, "at": at_ms })
    } else {
        json!({ "type": kind, "id": id, "done": true, "hand": true, "at": at_ms })
    }
}

/// "Never started": the tombstone every list and the cursor read that way (a plain delete would come back with the
/// next sync from a device that still holds the old record).
pub fn dismissed_record(kind: &str, id: &str, at_ms: f64) -> Value {
    json!({ "type": kind, "id": id, "dismissed": true, "at": at_ms })
}

pub fn mark_watched(agent: &ureq::Agent, shared: &Shared, kind: &str, id: &str) {
    let rec = shared.lock().map(|doc| watched_record(&doc, kind, id, now_ms())).unwrap_or_else(|_| json!({ "type": kind, "id": id, "done": true, "hand": true, "at": now_ms() }));
    put(agent, shared, "progress", key(kind, id), rec);
}

/// Mark as not watched, Forget my place, Remove from Continue Watching: all the one tombstone.
pub fn mark_unwatched(agent: &ureq::Agent, shared: &Shared, kind: &str, id: &str) {
    put(agent, shared, "progress", key(kind, id), dismissed_record(kind, id, now_ms()));
}

/// Writes one record of an account document (`doc`: "progress", "library"): at once in this app's copy, and in the
/// account in the background. The account's document is read again first, so what another device wrote meanwhile is
/// kept; if it cannot be read or understood, nothing is written (the record stays here and goes out with the next one).
pub fn put(agent: &ureq::Agent, shared: &Shared, doc: &'static str, k: String, rec: Value) {
    if let Ok(mut mine) = shared.lock() {
        merge(&mut mine, &k, rec.clone());
        keep_local(doc, &mine);
    }
    let Some(creds): Option<Creds> = account::load_creds() else { return };
    let (agent, shared, name) = (agent.clone(), shared.clone(), account::vkey(doc));
    std::thread::spawn(move || {
        let mut whole: Value = match account::kv_read(&agent, &creds, &name) {
            Ok(Some(text)) => match serde_json::from_str::<Value>(&text) {
                Ok(v) if v.is_object() => v,
                _ => return crate::log(&format!("{doc}: the account's copy could not be read, nothing written")),
            },
            Ok(None) => json!({}),
            Err(why) => return crate::log(&format!("{doc}: not saved ({why})")),
        };
        if merge(&mut whole, &k, rec) && account::kv_put(&agent, &creds, &name, &whole.to_string()) {
            if let Ok(mut mine) = shared.lock() {
                *mine = whole;
                keep_local(doc, &mine);
            }
        }
    });
}

/// This profile's copy of an account document kept on the TV (`progress_a.json`, `library_a.json`): without a
/// profile it is the only one, so what was watched and saved outlives a restart (the web player keeps its own the
/// same way); with one, it is the last copy seen.
fn local_file(doc: &str) -> std::path::PathBuf {
    account::data_dir().join(format!("{doc}_{}.json", account::viewer().0))
}

pub fn keep_local(doc: &str, v: &Value) {
    if account::read_only() {
        return;
    }
    let _ = std::fs::create_dir_all(account::data_dir());
    let _ = std::fs::write(local_file(doc), v.to_string());
}

/// The copy kept on the TV, when there is one.
pub fn load_local(doc: &str) -> Option<String> {
    std::fs::read_to_string(local_file(doc)).ok().filter(|t| serde_json::from_str::<Value>(t).is_ok_and(|v| v.is_object()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn film() -> Watch {
        Watch { kind: "movie".into(), id: "tt1".into(), name: "Film".into(), poster: "p".into(), back: "b".into() }
    }

    #[test]
    fn the_end_is_the_last_minute_or_ninety_percent_of_a_real_film() {
        assert!(ended(5950.0, 6000.0));
        assert!(ended(5400.0, 6000.0));
        assert!(!ended(5399.0, 6000.0));
        // A 100 s clip is not "a real film": only its last minute counts.
        assert!(!ended(30.0, 100.0));
        assert!(ended(41.0, 100.0));
        assert!(!ended(10.0, 0.0));
    }

    #[test]
    fn a_hand_mark_is_told_from_finishing_what_was_playing() {
        let doc = json!({ "series:tt2:1:3": {"type": "series", "id": "tt2:1:3", "pos": 300, "dur": 1200, "at": 5} });
        // part-way through: finishing it is a real watch, no hand
        let real = watched_record(&doc, "series", "tt2:1:3", 9.0);
        assert_eq!((real["done"].as_bool(), real.get("hand")), (Some(true), None));
        // never played here: a hand mark
        let hand = watched_record(&doc, "series", "tt2:1:4", 9.0);
        assert_eq!((hand["done"].as_bool(), hand["hand"].as_bool()), (Some(true), Some(true)));
        // the tombstone every list reads as never started
        let gone = dismissed_record("series", "tt2:1:3", 10.0);
        assert!(!resumable(&gone) && gone["dismissed"].as_bool() == Some(true));
        let mut d = doc.clone();
        assert!(merge(&mut d, "series:tt2:1:3", gone));
        assert_eq!(resume_at(&d, "series", "tt2:1:3"), None);
    }

    #[test]
    fn records_follow_the_web_players_rules() {
        assert!(record(&film(), 5.0, 6000.0, 1.0).is_none());
        let mid = record(&film(), 600.0, 6000.0, 7.0).unwrap();
        assert_eq!((mid["pos"].as_f64(), mid["dur"].as_f64(), mid["type"].as_str(), mid["at"].as_f64()), (Some(600.0), Some(6000.0), Some("movie"), Some(7.0)));
        assert!(resumable(&mid));
        let done = record(&film(), 5990.0, 6000.0, 9.0).unwrap();
        assert_eq!(done["done"].as_bool(), Some(true));
        assert!(done.get("pos").is_none() && !resumable(&done));
        assert!(record(&film(), 600.0, 0.0, 1.0).is_none());
    }

    #[test]
    fn the_last_episode_of_a_show_is_the_newest_record() {
        let doc = json!({
            "series:tt9:1:1": {"done": true, "at": 10},
            "series:tt9:1:2": {"pos": 300, "dur": 1500, "at": 30},
            "series:tt9:1:3": {"pos": 5, "dur": 1500, "at": 40},
            "series:tt90:1:1": {"done": true, "at": 99},
            "movie:tt9": {"pos": 300, "dur": 6000, "at": 50}
        });
        // Episode 3 was barely started (not worth resuming), so episode 2 is where the viewer is.
        assert_eq!(last_episode(&doc, "series", "tt9"), Some(("tt9:1:2".to_string(), false)));
        assert_eq!(last_episode(&doc, "series", "tt90"), Some(("tt90:1:1".to_string(), true)));
        assert_eq!(last_episode(&doc, "series", "tt1"), None);
    }

    #[test]
    fn resume_reads_the_record_and_the_newest_wins() {
        let mut doc = json!({});
        assert!(merge(&mut doc, "movie:tt1", record(&film(), 600.0, 6000.0, 10.0).unwrap()));
        assert_eq!(resume_at(&doc, "movie", "tt1"), Some(600.0));
        assert_eq!(resume_at(&doc, "movie", "tt2"), None);
        // An older write (another device, stale) must not undo a newer one.
        assert!(!merge(&mut doc, "movie:tt1", record(&film(), 100.0, 6000.0, 5.0).unwrap()));
        assert_eq!(resume_at(&doc, "movie", "tt1"), Some(600.0));
        assert!(merge(&mut doc, "movie:tt1", record(&film(), 5990.0, 6000.0, 20.0).unwrap()));
        assert_eq!(resume_at(&doc, "movie", "tt1"), None);
    }
}
