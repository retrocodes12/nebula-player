//! My List: the titles the viewer saved, in the account's `library` document
//! (the web player's records: adding writes the title, removing leaves a marker
//! so that an older copy on another device cannot bring it back).

use crate::addon::Item;
use crate::progress::{key, Shared};
use serde_json::{json, Value};

pub fn contains(doc: &Value, kind: &str, id: &str) -> bool {
    let rec = &doc[key(kind, id)];
    rec.is_object() && rec["removed"].as_bool() != Some(true)
}

/// The record that adds `item`, or the marker that takes it off.
pub fn record(item: &Item, add: bool, at_ms: f64) -> Value {
    if add {
        json!({ "type": item.kind, "id": item.id, "name": item.name, "poster": item.poster, "shape": "poster", "addonUrl": "", "at": at_ms })
    } else {
        json!({ "removed": true, "at": at_ms })
    }
}

/// Adds the title to My List or takes it off: at once in this app's copy, and in
/// the account in the background (read first, so nothing another device wrote is
/// lost; if it cannot be read, nothing is written). Returns whether it is now on the list.
pub fn toggle(agent: &ureq::Agent, shared: &Shared, item: &Item) -> bool {
    let add = shared.lock().map(|doc| !contains(&doc, &item.kind, &item.id)).unwrap_or(false);
    set(agent, shared, item, add);
    add
}

/// Puts the title on My List or takes it off (see `progress::put`).
pub fn set(agent: &ureq::Agent, shared: &Shared, item: &Item, add: bool) {
    crate::progress::put(agent, shared, "library", key(&item.kind, &item.id), record(item, add, crate::progress::now_ms()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::merge;

    #[test]
    fn adding_and_removing_leave_the_web_players_records() {
        let item = Item { id: "tt1".into(), kind: "movie".into(), name: "Film".into(), poster: "p".into(), ..Item::default() };
        let mut doc = json!({});
        assert!(!contains(&doc, "movie", "tt1"));
        merge(&mut doc, "movie:tt1", record(&item, true, 10.0));
        assert!(contains(&doc, "movie", "tt1"));
        assert_eq!(doc["movie:tt1"]["name"], "Film");
        merge(&mut doc, "movie:tt1", record(&item, false, 20.0));
        assert!(!contains(&doc, "movie", "tt1"));
        assert_eq!(doc["movie:tt1"], json!({"removed": true, "at": 20.0}));
        // A stale "add" from before the removal does not bring it back.
        merge(&mut doc, "movie:tt1", record(&item, true, 15.0));
        assert!(!contains(&doc, "movie", "tt1"));
    }
}
