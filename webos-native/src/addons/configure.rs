//! Configure (the web player's issue #14): an add-on whose manifest says it
//! has settings gets a Configure button. Its settings page opens on a phone
//! from a code, the phone sends back the new install address, and the add-on
//! takes it in place: same place in the list, same On or Off.
use super::{Addons, Mode};
use crate::account;
use crate::addon;
use crate::addonlist::{self, Entry};
use crate::ui::Services;
use std::sync::mpsc::Sender;

/// An add-on's settings page, from its address (`…/manifest.json` becomes `…/configure`).
pub fn page_of(url: &str) -> Option<String> {
    let at = url.find("/manifest.json")?;
    let rest = &url[at + 14..];
    (url.starts_with("http") && (rest.is_empty() || rest.starts_with(['?', '#']))).then(|| format!("{}/configure", &url[..at]))
}

/// The site an address is on, for saying where an add-on would move without showing the keys its path may carry.
pub fn host_of(url: &str) -> String {
    url.split("://").nth(1).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or("").to_lowercase()
}

/// Asks each add-on's manifest whether it has settings; the ones that do come back on `tx`.
pub fn look(agent: &ureq::Agent, entries: &[Entry], tx: Sender<String>) {
    for e in entries {
        let (agent, tx, url) = (agent.clone(), tx.clone(), e.url.clone());
        std::thread::spawn(move || {
            let m = addon::get_json(&agent, &url);
            let hints = m.as_ref().map(|m| &m["behaviorHints"]);
            if hints.is_some_and(|h| h["configurable"] == true || h["configurationRequired"] == true) && page_of(&url).is_some() {
                let _ = tx.send(url);
            }
        });
    }
}

impl Addons {
    /// Configure was pressed on `e`: the code to its settings page, and the wait for the phone's answer.
    pub(super) fn configure(&mut self, e: &Entry, sv: &Services) {
        let Some(page) = page_of(&e.url) else {
            self.note = ("This add-on has no settings page.".to_string(), sv.now + 6.0);
            return;
        };
        self.start_pair(sv, Some((e.url.clone(), e.name.clone(), page)));
    }

    /// The phone sent the add-on's new address: read it, and swap it in (asking first when it is another
    /// add-on or another site).
    pub(super) fn configured(&mut self, sv: &Services, old: &str, name: &str, sent: &str) {
        let Some(url) = addonlist::manifest_url(sent).filter(|u| u.contains("manifest.json")) else {
            self.note = ("Paste the new manifest URL or install link. It ends in /manifest.json.".to_string(), sv.now + 7.0);
            return;
        };
        if url == old {
            self.note = ("These settings are already saved.".to_string(), sv.now + 5.0);
            return;
        }
        self.busy = true;
        self.note = ("Reading the new settings\u{2026}".to_string(), sv.now + 30.0);
        let (agent, tx, old, name) = (sv.agent.clone(), self.tx.clone(), old.to_string(), name.to_string());
        std::thread::spawn(move || {
            let answer = match addon::get_json(&agent, &url) {
                Some(m) if m["name"].is_string() || m["id"].is_string() => {
                    let was = addon::get_json(&agent, &old);
                    let other = host_of(&url) != host_of(&old) || was.as_ref().and_then(|w| w["id"].as_str()).zip(m["id"].as_str()).is_some_and(|(a, b)| a != b);
                    let fresh = m["name"].as_str().unwrap_or(&name).to_string();
                    if other {
                        // Another add-on or another site: the viewer is asked first.
                        Err(format!("\u{3}{old}\u{0}{url}\u{0}{fresh}\u{0}{}", m["logo"].as_str().unwrap_or("")))
                    } else {
                        swap(&agent, &old, &url, &fresh, m["logo"].as_str().unwrap_or(""))
                    }
                }
                _ => Err("Couldn\u{2019}t read the new settings.".to_string()),
            };
            let _ = tx.send(answer);
        });
    }

    /// The viewer said yes to another add-on taking the place: the swap is made.
    pub(super) fn confirm_replace(&mut self, sv: &Services, old: String, new: String, name: String, logo: String) {
        self.busy = true;
        let (agent, tx) = (sv.agent.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(swap(&agent, &old, &new, &name, &logo));
        });
        self.mode = Mode::List;
    }
}

/// The swap itself: the list document changes, and the On or Off this TV keeps moves with it.
fn swap(agent: &ureq::Agent, old: &str, new: &str, name: &str, logo: &str) -> Result<serde_json::Value, String> {
    let at = addonlist::now_ms();
    let (o, n, nm, lg) = (old.to_string(), new.to_string(), name.to_string(), logo.to_string());
    let done = addonlist::change(agent, move |doc| addonlist::replace(doc, &o, &n, &nm, &lg, at))?;
    if account::addons_off().iter().any(|u| u == old) {
        account::set_addon_off(old, false);
        account::set_addon_off(new, true);
    }
    crate::log(&format!("addons: {name} uses its new settings"));
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_page_sits_beside_the_manifest() {
        assert_eq!(page_of("https://a.example/abc/manifest.json").as_deref(), Some("https://a.example/abc/configure"));
        assert_eq!(page_of("https://a.example/manifest.json?x=1").as_deref(), Some("https://a.example/configure"));
        assert_eq!(page_of("https://a.example/manifest.jsonx"), None);
        assert_eq!(host_of("https://user@Keys.Example:443/secret/manifest.json"), "keys.example:443");
    }
}
