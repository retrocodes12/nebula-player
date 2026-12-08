//! The viewer's add-on list as the account keeps it (`{list, removed, order,
//! orderAt}`), and the changes this app makes to it: add, remove, move. A
//! television nobody signed in on keeps the same document in a file.
use crate::account;
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub url: String,
    pub name: String,
    pub logo: String,
    /// Switched off on this device (the list keeps it).
    pub off: bool,
}

fn local_file() -> std::path::PathBuf {
    account::data_dir().join("addons.json")
}

pub fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

/// The add-ons in the viewer's order, the ones switched off here included.
pub fn entries(doc: &Value, off: &[String]) -> Vec<Entry> {
    account::addon_urls(&doc.to_string()).into_iter().map(|url| Entry { name: doc["list"][&url]["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("Add-on").to_string(), logo: doc["list"][&url]["logo"].as_str().unwrap_or("").to_string(), off: off.contains(&url), url }).collect()
}

fn shape(doc: &mut Value) {
    if !doc.is_object() {
        *doc = json!({});
    }
    for (key, empty) in [("list", json!({})), ("removed", json!({})), ("order", json!([]))] {
        if doc.get(key).is_none_or(|v| v.is_null()) {
            doc[key] = empty;
        }
    }
}

pub fn add(doc: &mut Value, url: &str, name: &str, logo: &str, at: f64) {
    shape(doc);
    let base = url.trim_end_matches("/manifest.json");
    doc["list"][url] = json!({ "name": name, "base": base, "logo": logo, "at": at });
    if let Some(order) = doc["order"].as_array_mut() {
        if !order.iter().any(|u| u == url) {
            order.push(json!(url));
        }
    }
    doc["orderAt"] = json!(at);
}

pub fn remove(doc: &mut Value, url: &str, at: f64) {
    shape(doc);
    if let Some(list) = doc["list"].as_object_mut() {
        list.remove(url);
    }
    doc["removed"][url] = json!(at);
    if let Some(order) = doc["order"].as_array_mut() {
        order.retain(|u| u != url);
    }
}

/// Puts `new` where `old` stood (Configure: an add-on's settings change, its place in the list stays).
/// `new` is never listed twice; `old` is marked removed so other devices drop it too.
pub fn replace(doc: &mut Value, old: &str, new: &str, name: &str, logo: &str, at: f64) {
    shape(doc);
    if old == new {
        return;
    }
    if let Some(list) = doc["list"].as_object_mut() {
        list.remove(new);
        list.remove(old);
    }
    let base = new.trim_end_matches("/manifest.json");
    doc["list"][new] = json!({ "name": name, "base": base, "logo": logo, "at": at });
    doc["removed"][old] = json!(at);
    if let Some(r) = doc["removed"].as_object_mut() {
        r.remove(new);
    }
    if let Some(order) = doc["order"].as_array_mut() {
        order.retain(|u| u != new);
        match order.iter().position(|u| u == old) {
            Some(i) => order[i] = json!(new),
            None => order.push(json!(new)),
        }
    }
    doc["orderAt"] = json!(at);
}

/// Moves `url` one place up (`by` −1) or down (+1) in the viewer's order.
pub fn shift(doc: &mut Value, url: &str, by: i32, at: f64) {
    shape(doc);
    let mut order = account::addon_urls(&doc.to_string());
    let Some(i) = order.iter().position(|u| u == url) else { return };
    let j = i as i32 + by;
    if j < 0 || j as usize >= order.len() {
        return;
    }
    order.swap(i, j as usize);
    doc["order"] = json!(order);
    doc["orderAt"] = json!(at);
}

/// The list as it stands: the profile's document in the account, else this device's file.
pub fn load(agent: &ureq::Agent) -> Result<Value, String> {
    let text = match account::load_creds() {
        Some(creds) => account::kv_read(agent, &creds, &account::vkey("addons"))?,
        None => std::fs::read_to_string(local_file()).ok(),
    };
    match text {
        Some(t) => serde_json::from_str::<Value>(&t).ok().filter(Value::is_object).ok_or_else(|| "the add-on list could not be read".to_string()),
        None => Ok(json!({})),
    }
}

/// Reads the list, applies `change`, writes it back. Nothing is written when it could not be read.
pub fn change(agent: &ureq::Agent, change: impl FnOnce(&mut Value)) -> Result<Value, String> {
    let mut doc = load(agent)?;
    if account::load_creds().is_none() && doc.as_object().is_some_and(|o| o.is_empty()) {
        // A television without an account starts from the add-on every new viewer has.
        add(&mut doc, &format!("{}/manifest.json", crate::boot::DEFAULT_ADDON), "Cinemeta", "", 1.0);
    }
    change(&mut doc);
    let stored = match account::load_creds() {
        Some(creds) => account::kv_put(agent, &creds, &account::vkey("addons"), &doc.to_string()),
        None => std::fs::create_dir_all(account::data_dir()).and_then(|_| std::fs::write(local_file(), doc.to_string())).is_ok(),
    };
    if stored {
        Ok(doc)
    } else {
        Err("the add-on list could not be saved".to_string())
    }
}

/// What the viewer typed or sent, as a manifest's web address; None when it is not one.
pub fn manifest_url(typed: &str) -> Option<String> {
    let t = typed.trim();
    let t = t.strip_prefix("stremio://").map(|rest| format!("https://{rest}")).unwrap_or_else(|| t.to_string());
    let t = if t.starts_with("http://") || t.starts_with("https://") { t } else { format!("https://{t}") };
    let (scheme, rest) = t.split_once("://")?;
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() || !host.contains('.') && !host.starts_with("localhost") || t.contains(char::is_whitespace) {
        return None;
    }
    let path = rest[host.len()..].split(['?', '#']).next().unwrap_or("").trim_end_matches('/');
    let path = path.strip_suffix("/manifest.json").or(path.strip_suffix("/configure")).unwrap_or(path);
    Some(format!("{scheme}://{host}{path}/manifest.json"))
}

/// What a row shows under an add-on's name: its site only. The rest of an
/// address often carries the viewer's own key or settings, which do not belong on a screen.
pub fn short(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    if path.is_empty() || path == "manifest.json" {
        host.to_string()
    } else {
        format!("{host} (set up for you)")
    }
}

/// A random string from `alphabet`, from the system's random source.
pub fn random(n: usize, alphabet: &[u8]) -> String {
    use std::io::Read;
    let mut bytes = vec![0u8; n];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).is_err() {
        let seed = now_ms() as u64;
        bytes.iter_mut().enumerate().for_each(|(i, b)| *b = (seed.wrapping_mul(6364136223846793005).wrapping_add(i as u64 * 1442695040888963407) >> 33) as u8);
    }
    bytes.iter().map(|b| alphabet[*b as usize % alphabet.len()] as char).collect()
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.trim().bytes().filter(|c| *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// What a phone sent to this television's pairing page: the add-on's address, scrambled with the key the QR code carried.
pub fn unscramble(message: &str, key: &str) -> Option<String> {
    let k = key.as_bytes();
    let plain: Vec<u8> = base64(message)?.iter().enumerate().map(|(i, b)| b ^ k[i % k.len()]).collect();
    String::from_utf8(plain).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configure_keeps_the_place_and_never_lists_twice() {
        let mut doc = json!({});
        for (u, n) in [("https://a/manifest.json", "A"), ("https://b/old/manifest.json", "B"), ("https://c/manifest.json", "C")] {
            add(&mut doc, u, n, "", 1.0);
        }
        replace(&mut doc, "https://b/old/manifest.json", "https://b/new/manifest.json", "B", "", 5.0);
        assert_eq!(doc["order"], json!(["https://a/manifest.json", "https://b/new/manifest.json", "https://c/manifest.json"]));
        assert!(doc["list"].get("https://b/old/manifest.json").is_none());
        assert_eq!(doc["removed"]["https://b/old/manifest.json"], json!(5.0));
        // Configured into an address that was already listed: one entry, at the old place.
        replace(&mut doc, "https://b/new/manifest.json", "https://c/manifest.json", "C", "", 6.0);
        assert_eq!(doc["order"], json!(["https://a/manifest.json", "https://c/manifest.json"]));
    }

    #[test]
    fn the_list_takes_adds_removes_and_moves() {
        let mut doc = json!({});
        add(&mut doc, "https://a/manifest.json", "A", "", 10.0);
        add(&mut doc, "https://b/manifest.json", "B", "logo", 11.0);
        add(&mut doc, "https://c/manifest.json", "", "", 12.0);
        let names = |d: &Value| entries(d, &["https://b/manifest.json".to_string()]).iter().map(|e| format!("{}{}", e.name, if e.off { "-" } else { "" })).collect::<Vec<_>>();
        assert_eq!(names(&doc), ["A", "B-", "Add-on"]);
        shift(&mut doc, "https://c/manifest.json", -1, 20.0);
        assert_eq!(names(&doc), ["A", "Add-on", "B-"]);
        shift(&mut doc, "https://a/manifest.json", -1, 21.0);
        assert_eq!(names(&doc), ["A", "Add-on", "B-"]);
        remove(&mut doc, "https://a/manifest.json", 30.0);
        assert_eq!(names(&doc), ["Add-on", "B-"]);
        assert_eq!(doc["removed"]["https://a/manifest.json"], json!(30.0));
        // Added again later, it is back.
        add(&mut doc, "https://a/manifest.json", "A", "", 40.0);
        assert_eq!(names(&doc), ["Add-on", "B-", "A"]);
    }

    #[test]
    fn a_row_shows_the_site_and_never_a_key() {
        assert_eq!(short("https://v3-cinemeta.strem.io/manifest.json"), "v3-cinemeta.strem.io");
        assert_eq!(short("https://x.example/secretkey123/manifest.json"), "x.example (set up for you)");
        assert!(!short("https://x.example/secretkey123/manifest.json").contains("secret"));
    }

    #[test]
    fn typed_addresses_become_manifest_addresses() {
        assert_eq!(manifest_url("torrentio.strem.fun").as_deref(), Some("https://torrentio.strem.fun/manifest.json"));
        assert_eq!(manifest_url("https://x.example/abc/manifest.json").as_deref(), Some("https://x.example/abc/manifest.json"));
        assert_eq!(manifest_url("stremio://x.example/cfg=1/manifest.json").as_deref(), Some("https://x.example/cfg=1/manifest.json"));
        assert_eq!(manifest_url("http://192.168.1.5:7000/").as_deref(), Some("http://192.168.1.5:7000/manifest.json"));
        assert_eq!(manifest_url("https://x.example/abc/configure").as_deref(), Some("https://x.example/abc/manifest.json"));
        assert_eq!(manifest_url("not an address"), None);
        assert_eq!(manifest_url("word"), None);
    }

    #[test]
    fn a_phones_message_is_unscrambled_with_the_codes_key() {
        // "https://a.b/manifest.json" XOR "Key" in base64, as the pairing page sends it.
        let key = "Key";
        let plain = "https://a.b/manifest.json";
        let scrambled: Vec<u8> = plain.bytes().enumerate().map(|(i, b)| b ^ key.as_bytes()[i % 3]).collect();
        const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut text = String::new();
        for chunk in scrambled.chunks(3) {
            let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                text.push(if i <= chunk.len() { TABLE[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
            }
        }
        assert_eq!(unscramble(&text, key).as_deref(), Some(plain));
        assert_eq!(unscramble("***", key), None);
        assert_eq!(random(16, b"0123456789abcdef").len(), 16);
    }
}
