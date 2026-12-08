//! The viewer's Nebula account: signing this television in by a code another
//! device approves, and reading the documents the account keeps in sync
//! (the add-on list, what was being watched).
pub mod api;

use crate::addon::Item;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;

/// The account's server (development: `NEBULA_CLOUD=<address>` points at a local copy of it).
pub const CLOUD: Cloud = Cloud;

pub struct Cloud;

impl std::fmt::Display for Cloud {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        static AT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        f.write_str(AT.get_or_init(|| std::env::var("NEBULA_CLOUD").unwrap_or_else(|_| "https://play.rifflehq.in/cloud".to_string())))
    }
}
pub const SITE: &str = "https://play.rifflehq.in";

#[derive(Clone)]
pub struct Creds {
    pub gid: String,
    pub token: String,
    /// The profile's name, for "Signed in as".
    pub name: String,
}

pub struct Code {
    pub code: String,
    pub poll: String,
}

pub enum Poll {
    Pending,
    Expired,
    Linked(Creds),
}

/// A test run that must leave the account as it found it: nothing is written to the cloud.
static READ_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_read_only(on: bool) {
    READ_ONLY.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn read_only() -> bool {
    READ_ONLY.load(std::sync::atomic::Ordering::Relaxed)
}

/// Who is watching: the profile's letter ('a' is the account's own documents)
/// and whether it uses the first profile's add-ons.
static VIEWER: std::sync::Mutex<Option<(String, bool)>> = std::sync::Mutex::new(None);

pub fn viewer() -> (String, bool) {
    let mut held = VIEWER.lock().unwrap_or_else(|e| e.into_inner());
    held.get_or_insert_with(|| {
        let v: Value = std::fs::read(data_dir().join("viewer.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        let id = v["id"].as_str().filter(|i| matches!(*i, "b" | "c" | "d" | "e" | "f")).unwrap_or("a");
        (id.to_string(), v["shares"].as_bool().unwrap_or(false))
    })
    .clone()
}

/// Makes `id` the profile in use, here and at the next launch.
pub fn set_viewer(id: &str, shares: bool) {
    *VIEWER.lock().unwrap_or_else(|e| e.into_inner()) = Some((id.to_string(), shares));
    let _ = std::fs::create_dir_all(data_dir());
    let _ = std::fs::write(data_dir().join("viewer.json"), json!({ "id": id, "shares": shares }).to_string());
}

/// A per-profile document's name in the account: the first profile's are plain
/// ("progress"), the others carry their letter ("progress_b"); a profile that
/// shares the first one's add-ons reads plain "addons".
pub fn vkey_of(key: &str, id: &str, shares: bool) -> String {
    if id == "a" || (key == "addons" && shares) {
        key.to_string()
    } else {
        format!("{key}_{id}")
    }
}

pub fn vkey(key: &str) -> String {
    let (id, shares) = viewer();
    vkey_of(key, &id, shares)
}

/// Where this app keeps its own files: beside the program on a television
/// (that folder is the app's), under the home folder on a computer.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NEBULA_DATA") {
        return PathBuf::from(dir);
    }
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
    match beside {
        Some(dir) if dir.join("appinfo.json").exists() => dir.join("data"),
        _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share/nebula-native"),
    }
}

/// Development: with `NEBULA_FAKE_CLOUD=<folder>` the account's documents are
/// files in that folder (`<key>.json`) and nothing goes to the real cloud.
fn fake_cloud() -> Option<PathBuf> {
    std::env::var_os("NEBULA_FAKE_CLOUD").map(PathBuf::from)
}

/// This device's own choices, read from its file once and kept here: Settings asks for some every frame it draws,
/// and a file read per frame on a TV's flash is time the frame does not have. This app is the file's only writer.
static DEVICE: std::sync::Mutex<Option<Value>> = std::sync::Mutex::new(None);

fn with_device<T>(f: impl FnOnce(&mut Value) -> T) -> T {
    let mut held = DEVICE.lock().unwrap_or_else(|e| e.into_inner());
    let v = held.get_or_insert_with(|| std::fs::read(data_dir().join("device.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).filter(Value::is_object).unwrap_or_else(|| json!({})));
    f(v)
}

/// A choice that belongs to this device alone (never synced): "" when it was never made.
pub fn device(key: &str) -> String {
    with_device(|v| v[key].as_str().unwrap_or("").to_string())
}

pub fn set_device(key: &str, value: &str) {
    let doc = with_device(|v| {
        v[key] = json!(value);
        v.to_string()
    });
    let _ = std::fs::create_dir_all(data_dir());
    let _ = std::fs::write(data_dir().join("device.json"), doc);
}

/// The add-ons switched off on this device (the account's list keeps them).
pub fn addons_off() -> Vec<String> {
    std::fs::read(data_dir().join("addons_off.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn set_addon_off(url: &str, off: bool) {
    let mut list = addons_off();
    list.retain(|u| u != url);
    if off {
        list.push(url.to_string());
    }
    let _ = std::fs::create_dir_all(data_dir());
    let _ = std::fs::write(data_dir().join("addons_off.json"), json!(list).to_string());
}

pub fn load_creds() -> Option<Creds> {
    if fake_cloud().is_some() {
        return Some(Creds { gid: "0".repeat(16), token: "0".repeat(32), name: "Fixture".into() });
    }
    let v: Value = serde_json::from_slice(&std::fs::read(data_dir().join("account.json")).ok()?).ok()?;
    let field = |k: &str| v[k].as_str().map(str::to_string);
    Some(Creds { gid: field("gid")?, token: field("token")?, name: field("name").unwrap_or_default() })
}

pub fn save_creds(c: &Creds) {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("account.json"), json!({ "gid": c.gid, "token": c.token, "name": c.name }).to_string());
}

/// Signs this device out (the account itself is untouched).
pub fn forget() {
    let _ = std::fs::remove_file(data_dir().join("account.json"));
    set_viewer("a", false);
}

/// The titles on My List, newest first. A removed title leaves a marker behind, which is skipped.
pub fn library(doc: &str) -> Vec<Item> {
    let Ok(v) = serde_json::from_str::<Value>(doc) else { return Vec::new() };
    let mut rows: Vec<(f64, Item)> = Vec::new();
    for rec in v.as_object().into_iter().flat_map(|o| o.values()) {
        let text = |k: &str| rec[k].as_str().unwrap_or("").to_string();
        if rec["removed"].as_bool() == Some(true) || text("id").is_empty() || text("name").is_empty() {
            continue;
        }
        rows.push((rec["at"].as_f64().unwrap_or(0.0), Item { id: text("id"), kind: text("type"), name: text("name"), poster: text("poster"), ..Item::default() }));
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    rows.into_iter().map(|(_, item)| item).collect()
}

pub fn creds_of(v: &Value) -> Option<Creds> {
    let (gid, token) = (v["gid"].as_str()?, v["token"].as_str()?);
    let ok = gid.len() == 16 && token.len() == 32 && gid.chars().chain(token.chars()).all(|c| c.is_ascii_hexdigit());
    let name = v["profile"]["name"].as_str().filter(|n| !n.is_empty()).or(v["profile"]["handle"].as_str()).unwrap_or("").to_string();
    ok.then(|| Creds { gid: gid.to_string(), token: token.to_string(), name })
}

/// Asks the cloud for a sign-in code to show on screen.
pub fn tv_code(agent: &ureq::Agent) -> Option<Code> {
    let body = json!({ "device": { "name": "LG TV", "plat": "webos" } }).to_string();
    let mut resp = agent.post(&format!("{CLOUD}/v1/tv")).header("content-type", "application/json").send(body.as_str()).ok()?;
    let v: Value = serde_json::from_str(&resp.body_mut().read_to_string().ok()?).ok()?;
    Some(Code { code: v["code"].as_str()?.to_string(), poll: v["poll"].as_str()?.to_string() })
}

/// Whether the code has been approved yet. Approved credentials are handed over once.
pub fn tv_poll(agent: &ureq::Agent, poll: &str) -> Poll {
    let Ok(mut resp) = agent.get(&format!("{CLOUD}/v1/tv/{poll}")).config().http_status_as_error(false).timeout_global(Some(Duration::from_secs(10))).build().call() else { return Poll::Pending };
    if resp.status().as_u16() == 404 {
        return Poll::Expired;
    }
    let v: Value = resp.body_mut().read_to_string().ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    creds_of(&v).map_or(Poll::Pending, Poll::Linked)
}

/// One synced document of the account, as the text it was stored as.
pub fn kv_get(agent: &ureq::Agent, c: &Creds, key: &str) -> Option<String> {
    if let Some(dir) = fake_cloud() {
        return std::fs::read_to_string(dir.join(format!("{key}.json"))).ok();
    }
    // Why a document did not come is worth a line (never the address or the token): "404" is simply "none yet".
    match crate::images::with_retry(|| agent.get(&format!("{CLOUD}/v1/kv/{key}")).header("authorization", &format!("Bearer {}.{}", c.gid, c.token)).call()) {
        Ok(mut resp) => {
            let v: Value = serde_json::from_str(&resp.body_mut().read_to_string().ok()?).ok()?;
            v["v"].as_str().map(str::to_string)
        }
        Err(ureq::Error::StatusCode(404)) => None,
        Err(ureq::Error::StatusCode(code)) => {
            crate::log(&format!("account: {key} not read, the cloud answered {code}"));
            None
        }
        Err(why) => {
            // The address holds nothing private (the sign-in travels in a header), so the reason can be told whole.
            crate::log(&format!("account: {key} not read, no answer from the cloud ({why})"));
            None
        }
    }
}

/// One synced document for a careful writer: Ok(None) only when the cloud says
/// the account has no such document; Err when the cloud could not be asked, so
/// that nobody mistakes "could not read" for "empty" and writes over it.
pub fn kv_read(agent: &ureq::Agent, c: &Creds, key: &str) -> Result<Option<String>, String> {
    if let Some(dir) = fake_cloud() {
        return Ok(std::fs::read_to_string(dir.join(format!("{key}.json"))).ok());
    }
    let mut resp = crate::images::with_retry(|| agent.get(&format!("{CLOUD}/v1/kv/{key}")).header("authorization", &format!("Bearer {}.{}", c.gid, c.token)).config().http_status_as_error(false).build().call()).map_err(|e| e.to_string())?;
    match resp.status().as_u16() {
        200 => {
            let v: Value = serde_json::from_str(&resp.body_mut().read_to_string().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            v["v"].as_str().map(|s| Some(s.to_string())).ok_or_else(|| "the cloud's answer had no document".to_string())
        }
        404 => Ok(None),
        other => Err(format!("the cloud answered {other}")),
    }
}

/// Stores one synced document of the account. True when the cloud took it.
pub fn kv_put(agent: &ureq::Agent, c: &Creds, key: &str, v: &str) -> bool {
    if read_only() {
        crate::log(&format!("read-only run: {key} not written"));
        return false;
    }
    if let Some(dir) = fake_cloud() {
        return std::fs::write(dir.join(format!("{key}.json")), v).is_ok();
    }
    let body = json!({ "v": v }).to_string();
    crate::images::with_retry(|| agent.put(&format!("{CLOUD}/v1/kv/{key}")).header("authorization", &format!("Bearer {}.{}", c.gid, c.token)).header("content-type", "application/json").send(body.as_str())).is_ok()
}

/// The add-on addresses in the account's list, in the viewer's order. An entry
/// removed after it was last added stays out.
pub fn addon_urls(doc: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<Value>(doc) else { return Vec::new() };
    let Some(list) = v["list"].as_object() else { return Vec::new() };
    let present = |url: &str| list.get(url).is_some_and(|e| e["at"].as_f64().unwrap_or(0.0) >= v["removed"][url].as_f64().unwrap_or(-1.0));
    let mut out: Vec<String> = v["order"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|u| present(u)).map(str::to_string).collect();
    for url in list.keys() {
        if present(url) && !out.iter().any(|u| u == url) {
            out.push(url.clone());
        }
    }
    out
}

/// "1h 59m left", "20m left": what is left of something, in the web player's words.
pub fn time_left(secs: f64) -> String {
    let mins = (secs.max(0.0) / 60.0).ceil() as i64;
    if mins >= 60 {
        format!("{}h {}m left", mins / 60, mins % 60)
    } else {
        format!("{}m left", mins.max(1))
    }
}

/// What the viewer was in the middle of, newest first: one entry per film or
/// show, with how far along it is (0 to 1).
pub fn continue_watching(doc: &str) -> Vec<(Item, f32)> {
    let Ok(v) = serde_json::from_str::<Value>(doc) else { return Vec::new() };
    let mut rows: Vec<(f64, Item, f32)> = Vec::new();
    for rec in v.as_object().into_iter().flat_map(|o| o.values()) {
        let (pos, dur) = (rec["pos"].as_f64().unwrap_or(0.0), rec["dur"].as_f64().unwrap_or(0.0));
        if !crate::progress::resumable(rec) {
            continue;
        }
        let text = |k: &str| rec[k].as_str().unwrap_or("").to_string();
        let kind = text("type");
        // An episode's record is filed under the show: "tt123:1:2" belongs to "tt123".
        let full = text("id");
        let id = if kind == "series" { full.split(':').next().unwrap_or("").to_string() } else { full.clone() };
        if id.is_empty() || text("name").is_empty() {
            continue;
        }
        // What the card's corner says: the episode, and how long is left.
        let episode = full.split(':').skip(1).collect::<Vec<_>>();
        let left = time_left(dur - pos);
        let note = if kind == "series" && episode.len() == 2 { format!("S{} E{} · {left}", episode[0], episode[1]) } else { left };
        let item = Item { id, kind, name: text("name"), poster: text("poster"), background: text("back"), note, ..Item::default() };
        rows.push((rec["at"].as_f64().unwrap_or(0.0), item, (pos / dur).clamp(0.0, 1.0) as f32));
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<(Item, f32)> = Vec::new();
    for (_, item, part) in rows {
        if !out.iter().any(|(i, _)| i.id == item.id && i.kind == item.kind) {
            out.push((item, part));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_addon_list_keeps_its_order_and_drops_what_was_removed() {
        let doc = json!({
            "list": { "https://a/manifest.json": {"at": 10}, "https://b/manifest.json": {"at": 10}, "https://c/manifest.json": {"at": 30}, "https://d/manifest.json": {"at": 5} },
            "removed": { "https://b/manifest.json": 20, "https://c/manifest.json": 20 },
            "order": ["https://c/manifest.json", "https://b/manifest.json", "https://a/manifest.json", "https://gone/manifest.json"]
        })
        .to_string();
        // b was removed after it was added; c was added again after its removal; d is in no order yet.
        assert_eq!(addon_urls(&doc), ["https://c/manifest.json", "https://a/manifest.json", "https://d/manifest.json"]);
        assert!(addon_urls("not json").is_empty());
    }

    #[test]
    fn continue_watching_is_newest_first_one_per_show() {
        let doc = json!({
            "movie:tt1": {"type": "movie", "id": "tt1", "name": "Film", "pos": 600, "dur": 6000, "at": 100, "back": "b1"},
            "series:tt2:1:3": {"type": "series", "id": "tt2:1:3", "name": "Show", "pos": 300, "dur": 1200, "at": 300},
            "series:tt2:1:2": {"type": "series", "id": "tt2:1:2", "name": "Show", "pos": 100, "dur": 1200, "at": 200},
            "movie:tt3": {"type": "movie", "id": "tt3", "name": "Seen", "done": true, "at": 400},
            "movie:tt4": {"type": "movie", "id": "tt4", "dismissed": true, "at": 500}
        })
        .to_string();
        let rows = continue_watching(&doc);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].0.id.as_str(), rows[0].0.kind.as_str(), rows[0].1), ("tt2", "series", 0.25));
        assert_eq!((rows[1].0.id.as_str(), rows[1].0.background.as_str(), rows[1].1), ("tt1", "b1", 0.1));
        assert_eq!((rows[0].0.note.as_str(), rows[1].0.note.as_str()), ("S1 E3 · 15m left", "1h 30m left"));
        assert_eq!((time_left(30.0).as_str(), time_left(7199.0).as_str()), ("1m left", "2h 0m left"));
    }

    #[test]
    fn my_list_is_newest_first_without_what_was_removed() {
        let doc = json!({
            "movie:tt1": {"type": "movie", "id": "tt1", "name": "Old", "at": 1},
            "series:tt2": {"type": "series", "id": "tt2", "name": "New", "poster": "p", "at": 9},
            "movie:tt3": {"removed": true, "at": 20}
        })
        .to_string();
        let list = library(&doc);
        assert_eq!(list.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["New", "Old"]);
        assert_eq!(list[0].kind, "series");
    }

    #[test]
    fn each_profile_has_its_own_documents() {
        assert_eq!(vkey_of("progress", "a", false), "progress");
        assert_eq!(vkey_of("progress", "c", false), "progress_c");
        assert_eq!(vkey_of("addons", "c", false), "addons_c");
        // A profile that shares the first one's add-ons still keeps its own history.
        assert_eq!(vkey_of("addons", "c", true), "addons");
        assert_eq!(vkey_of("library", "c", true), "library_c");
    }

    #[test]
    fn credentials_must_look_like_credentials() {
        let good = json!({"gid": "0123456789abcdef", "token": "0123456789abcdef0123456789abcdef", "profile": {"handle": "sam", "name": ""}});
        let c = creds_of(&good).unwrap();
        assert_eq!(c.name, "sam");
        assert!(creds_of(&json!({"pending": true})).is_none());
        assert!(creds_of(&json!({"gid": "short", "token": "0123456789abcdef0123456789abcdef"})).is_none());
    }
}
