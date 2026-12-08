//! A title's stars (1 to 5), as the og keeps them: the account's `ratings` document,
//! one record a title ("movie:tt0816692" → {type, id, name, poster, shape, rating, at},
//! or {removed, at} once taken back), the newer record winning when two devices meet.
use crate::account;
use crate::addon::Item;
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};

fn doc() -> &'static Mutex<Option<Value>> {
    static DOC: OnceLock<Mutex<Option<Value>>> = OnceLock::new();
    DOC.get_or_init(|| Mutex::new(None))
}

/// Lets the ratings read go (another account or profile signed in: they are read again).
pub fn forget() {
    if let Ok(mut d) = doc().lock() {
        *d = None;
    }
}

/// Reads the account's ratings once, in the background (a title page asks for it as it opens).
pub fn load(agent: &ureq::Agent) {
    if doc().lock().map_or(true, |d| d.is_some()) {
        return;
    }
    let Some(creds) = account::load_creds() else { return };
    let agent = agent.clone();
    std::thread::spawn(move || {
        let read = match account::kv_read(&agent, &creds, "ratings") {
            Ok(Some(text)) => serde_json::from_str::<Value>(&text).ok().filter(Value::is_object),
            // No ratings yet: an empty one, so the next title page does not ask again.
            Ok(None) => Some(json!({})),
            Err(_) => None,
        };
        if let (Some(v), Ok(mut d)) = (read, doc().lock()) {
            if d.is_none() {
                *d = Some(v);
            }
        }
    });
}

/// Every title rated (not taken back), newest first: what Friends shares.
pub fn all() -> Vec<Value> {
    let mut out: Vec<Value> = doc().lock().ok().and_then(|d| d.as_ref().and_then(|d| d.as_object().map(|o| o.values().filter(|r| r["rating"].as_u64().unwrap_or(0) > 0 && r["removed"].as_bool() != Some(true)).cloned().collect()))).unwrap_or_default();
    out.sort_by(|a, b| b["at"].as_f64().unwrap_or(0.0).total_cmp(&a["at"].as_f64().unwrap_or(0.0)));
    out
}

/// The stars the viewer gave a title (0 = none).
pub fn of(kind: &str, id: &str) -> u8 {
    let k = crate::progress::key(kind, id);
    doc().lock().ok().and_then(|d| d.as_ref().and_then(|d| d[&k]["rating"].as_u64())).unwrap_or(0).min(5) as u8
}

fn record(item: &Item, stars: u8, at: f64) -> Value {
    if stars == 0 {
        json!({ "removed": true, "at": at as i64 })
    } else {
        json!({ "type": item.kind, "id": item.id, "name": item.name, "poster": item.poster, "shape": "poster", "rating": stars, "at": at as i64 })
    }
}

/// Puts `rec` under `k` unless the record there is newer. True when it changed the document.
fn merge(doc: &mut Value, k: &str, rec: Value) -> bool {
    if doc[k]["at"].as_f64().unwrap_or(0.0) > rec["at"].as_f64().unwrap_or(0.0) {
        return false;
    }
    doc[k] = rec;
    true
}

/// Gives a title `stars` (0 takes them back): here at once, then in the account.
pub fn set(agent: &ureq::Agent, item: &Item, stars: u8) {
    let at = crate::addonlist::now_ms();
    let k = crate::progress::key(&item.kind, &item.id);
    let rec = record(item, stars, at);
    if let Ok(mut d) = doc().lock() {
        merge(d.get_or_insert_with(|| json!({})), &k, rec.clone());
    }
    let Some(creds) = account::load_creds() else { return };
    let agent = agent.clone();
    std::thread::spawn(move || {
        let mut cloud: Value = match account::kv_read(&agent, &creds, "ratings") {
            Ok(Some(text)) => match serde_json::from_str::<Value>(&text) {
                Ok(v) if v.is_object() => v,
                _ => return crate::log("ratings: the account's ratings could not be read, nothing written"),
            },
            Ok(None) => json!({}),
            Err(why) => return crate::log(&format!("ratings: not saved ({why})")),
        };
        if merge(&mut cloud, &k, rec) && account::kv_put(&agent, &creds, "ratings", &cloud.to_string()) {
            if let Ok(mut d) = doc().lock() {
                *d = Some(cloud);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_record_wins_and_taking_stars_back_is_a_record() {
        let item = Item { kind: "movie".into(), id: "tt1".into(), name: "A".into(), ..Item::default() };
        let mut d = json!({});
        assert!(merge(&mut d, "movie:tt1", record(&item, 4, 10.0)));
        assert_eq!(d["movie:tt1"]["rating"], 4);
        assert!(!merge(&mut d, "movie:tt1", record(&item, 2, 5.0)), "an older record does not win");
        assert!(merge(&mut d, "movie:tt1", record(&item, 0, 20.0)));
        assert_eq!(d["movie:tt1"]["removed"], true);
    }
}
