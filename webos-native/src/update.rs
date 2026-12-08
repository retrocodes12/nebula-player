//! Is there a newer Nebula Beta? The Homebrew Channel feed the TV installed it from (`apps.json` on the site) names
//! the version it serves; when that is newer than this build, Home says so once and Settings › About keeps saying it
//! (the web player's update notice reads its player-version.json the same way). Asked once at launch, in the
//! background; a feed that cannot be read says nothing.
use serde_json::Value;
use std::sync::Mutex;

const ID: &str = "com.nebula.player.native";
static NEWER: Mutex<Option<String>> = Mutex::new(None);

/// The newer version the feed serves, once known.
pub fn newer() -> Option<String> {
    NEWER.lock().ok().and_then(|v| v.clone())
}

/// "0.10.0" is newer than "0.9.2": compared number by number.
pub fn newer_than(a: &str, b: &str) -> bool {
    let nums = |v: &str| v.split(['.', '-']).take(3).map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    nums(a) > nums(b)
}

/// The version the feed serves for this app.
pub fn feed_version(feed: &Value) -> Option<String> {
    feed["packages"].as_array()?.iter().find(|p| p["id"] == ID)?["manifest"]["version"].as_str().map(str::to_string)
}

pub fn check(agent: &ureq::Agent) {
    let agent = agent.clone();
    std::thread::spawn(move || {
        crate::ui::background();
        let Some(feed) = crate::addon::get_json(&agent, &format!("{}/apps.json", crate::account::SITE)) else { return };
        let Some(v) = feed_version(&feed) else { return };
        if newer_than(&v, env!("CARGO_PKG_VERSION")) {
            crate::log(&format!("update: the feed serves {v}, this is {}", env!("CARGO_PKG_VERSION")));
            if let Ok(mut held) = NEWER.lock() {
                *held = Some(v);
            }
        }
    });
}

/// What Home says once (and About under the version).
pub fn words(v: &str) -> String {
    format!("Nebula Beta {v} is out. Update it in Homebrew Channel.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_newer_beta_in_the_feed_is_noticed() {
        assert!(newer_than("0.5.0", "0.4.0") && newer_than("0.10.0", "0.9.2") && newer_than("1.0.0", "0.99.9"));
        assert!(!newer_than("0.4.0", "0.4.0") && !newer_than("0.3.9", "0.4.0"));
        let feed = json!({ "packages": [{ "id": "com.nebula.player", "manifest": { "version": "1.138.0" } }, { "id": ID, "manifest": { "version": "0.5.0" } }] });
        assert_eq!(feed_version(&feed).as_deref(), Some("0.5.0"));
        assert_eq!(feed_version(&json!({})), None);
    }
}
