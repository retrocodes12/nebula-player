//! Loading Home: which add-ons, and the account's documents that go with them.
use crate::opts::Opts;
use crate::{account, addon};
use std::sync::mpsc::Sender;

pub const DEFAULT_ADDON: &str = "https://v3-cinemeta.strem.io";

/// Starts loading Home: the add-ons named on the command line, else the
/// signed-in profile's own list, else the one every new viewer starts with.
/// A signed-in profile's history, list and settings are fetched alongside.
pub fn start_load(agent: &ureq::Agent, opts: &Opts, tx: Sender<addon::Msg>) {
    let (agent, rows, cards, named) = (agent.clone(), opts.rows, opts.cards, opts.addons.clone());
    let Some(creds) = account::load_creds() else {
        // Nobody signed in: what was watched and saved on this TV, kept here.
        for (doc, wrap) in [("progress", addon::Msg::Progress as fn(String) -> addon::Msg), ("library", addon::Msg::Library)] {
            if let Some(text) = crate::progress::load_local(doc) {
                let _ = tx.send(wrap(text));
            }
        }
        // The add-ons this TV was given itself, else the one every new viewer starts with.
        let mut urls = named;
        if urls.is_empty() {
            let (off, doc) = (account::addons_off(), std::fs::read_to_string(account::data_dir().join("addons.json")).unwrap_or_default());
            urls = account::addon_urls(&doc).into_iter().filter(|u| !off.contains(u)).collect();
        }
        if urls.is_empty() {
            urls.push(DEFAULT_ADDON.to_string());
        }
        return addon::load(agent, urls, rows, cards, tx);
    };
    // One after another on one thread (the television fails connections made side by side): the profiles first
    // (Home stays dark until it is known whether to ask who is watching), then the add-on list so that Home can
    // start loading while the rest arrives.
    std::thread::spawn(move || {
        let viewers = account::kv_get(&agent, &creds, "viewers").unwrap_or_default();
        let people = account::kv_get(&agent, &creds, "people").unwrap_or_default();
        let _ = tx.send(addon::Msg::People(viewers, people));
        let mut urls = named;
        if urls.is_empty() {
            let off = account::addons_off();
            urls = account::kv_get(&agent, &creds, &account::vkey("addons")).map(|doc| account::addon_urls(&doc)).unwrap_or_default();
            crate::log(&format!("account: {} add-ons in the list, {} switched off here", urls.len(), off.len()));
            urls.retain(|u| !off.contains(u));
        }
        if urls.is_empty() {
            urls.push(DEFAULT_ADDON.to_string());
        }
        addon::load(agent.clone(), urls, rows, cards, tx.clone());
        let ask = |key: String, wrap: fn(String) -> addon::Msg| {
            if let Some(doc) = account::kv_get(&agent, &creds, &key) {
                let _ = tx.send(wrap(doc));
            }
        };
        ask(account::vkey("progress"), addon::Msg::Progress);
        // The viewer's own Seekr key (scrub pictures), the profile's or else the account's.
        // (none: the key of the profile before is let go)
        let seekr = account::kv_get(&agent, &creds, &account::vkey("seekr")).or_else(|| account::kv_get(&agent, &creds, "seekr"));
        crate::seekr::arrived(seekr.as_deref().unwrap_or(""));
        ask(account::vkey("settings"), addon::Msg::Settings);
        ask(account::vkey("library"), addon::Msg::Library);
        ask("sub_style".to_string(), addon::Msg::SubStyle);
    });
}
