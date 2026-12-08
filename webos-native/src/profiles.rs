//! Settings › Profile › Manage profiles, as the web player keeps them: up to
//! six, the first two in the account's `viewers` document and the rest in
//! `people` with everyone's extras. A new profile takes the lowest free slot
//! (its old documents taken off the account first); a removed one takes its
//! documents with it.
use crate::account::{self, api};
use crate::keys::{Keyboard, Typed};
use crate::render::{Renderer, WHITE};
use crate::text::{Text, MEDIUM, SEMIBOLD};
use crate::theme::{self, INK, INK2, INK3, LEFT, RIGHT};
use crate::ui::{px, Button, Nav, Screen, Services};
use crate::who::{self, Profile};
use serde_json::{json, Map, Value};
use std::sync::mpsc::{channel, Receiver, Sender};

const MOST: usize = 6;
const SLOTS: [&str; 5] = ["b", "c", "d", "e", "f"];
/// The documents each profile has of its own.
const OWN: [&str; 5] = ["progress", "library", "addons", "track", "settings"];
pub const COLOURS: [&str; 8] = ["#E50914", "#0A84FF", "#30D158", "#BF5AF2", "#FF9F0A", "#FF375F", "#64D2FF", "#636366"];

fn default_colour(id: &str) -> &'static str {
    match id {
        "b" => "#0A84FF",
        "c" => "#30D158",
        "d" => "#BF5AF2",
        "e" => "#FF9F0A",
        "f" => "#FF375F",
        _ => "#E50914",
    }
}

/// Every profile's raw entry (`id`, `name`, `av`, `lock`) and the extras by id (`pic`, `share`, `born`).
pub fn split(viewers: &Value, people: &Value) -> (Vec<Value>, Map<String, Value>) {
    let mut all: Vec<Value> = viewers["list"].as_array().into_iter().flatten().filter(|v| matches!(v["id"].as_str(), Some("a" | "b"))).cloned().collect();
    all.extend(people["list"].as_array().into_iter().flatten().filter(|v| matches!(v["id"].as_str(), Some("c" | "d" | "e" | "f"))).cloned());
    all.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    all.dedup_by(|a, b| a["id"] == b["id"]);
    (all, people["x"].as_object().cloned().unwrap_or_default())
}

/// The two documents again from the entries and extras, stamped now.
pub fn join(all: &[Value], x: &Map<String, Value>, at: f64) -> (Value, Value) {
    let basic = |v: &Value| {
        let mut o = json!({ "id": v["id"], "name": v["name"].as_str().unwrap_or("").chars().take(24).collect::<String>(), "av": v["av"].as_str().unwrap_or("") });
        if v["lock"].is_object() {
            o["lock"] = v["lock"].clone();
        }
        o
    };
    let two: Vec<Value> = all.iter().filter(|v| v["id"].as_str() <= Some("b")).map(basic).collect();
    let more: Vec<Value> = all.iter().filter(|v| v["id"].as_str() > Some("b")).map(basic).collect();
    let ids: Vec<&str> = all.iter().filter_map(|v| v["id"].as_str()).collect();
    let x: Map<String, Value> = x.iter().filter(|(k, v)| ids.contains(&k.as_str()) && v.as_object().is_some_and(|o| !o.is_empty())).map(|(k, v)| (k.clone(), v.clone())).collect();
    (json!({ "at": at, "list": two }), json!({ "at": at, "list": more, "x": x }))
}

/// The lowest free slot, while there is room.
pub fn free_slot(all: &[Value]) -> Option<&'static str> {
    (all.len().max(1) < MOST).then(|| SLOTS.iter().copied().find(|s| !all.iter().any(|v| v["id"] == *s))).flatten()
}

enum Msg {
    Done(Vec<Profile>, String),
    Failed(String),
}

pub struct Profiles {
    at: usize,
    col: usize,
    typing: Option<(String, Keyboard)>,
    armed: Option<(String, f32)>,
    note: (String, f32),
    busy: bool,
    rx: Receiver<Msg>,
    tx: Sender<Msg>,
}

impl Profiles {
    pub fn new() -> Profiles {
        let (tx, rx) = channel();
        Profiles { at: 0, col: 0, typing: None, armed: None, note: (String::new(), 0.0), busy: false, rx, tx }
    }

    /// A change to the lists: both documents read again first (nothing is written when that fails), changed, stored.
    /// `f` may name documents to take off the account once both lists are stored (never before: a failed write must
    /// not leave a listed profile without its history).
    fn change(&mut self, sv: &Services, done: &str, f: impl FnOnce(&mut Vec<Value>, &mut Map<String, Value>, &ureq::Agent) -> Result<Vec<String>, String> + Send + 'static) {
        let Some(creds) = account::load_creds() else {
            self.note = ("Sign in first. Profiles live on your account.".into(), sv.now + 6.0);
            return;
        };
        self.busy = true;
        let (agent, tx, done, name) = (sv.agent.clone(), self.tx.clone(), done.to_string(), creds.name.clone());
        std::thread::spawn(move || {
            let read = |k: &str| account::kv_read(&agent, &creds, k).map(|t| t.and_then(|t| serde_json::from_str::<Value>(&t).ok()).unwrap_or(Value::Null));
            let (Ok(viewers), Ok(people)) = (read("viewers"), read("people")) else {
                let _ = tx.send(Msg::Failed("Your profiles could not be read. Nothing was changed.".into()));
                return;
            };
            let (mut all, mut x) = split(&viewers, &people);
            if !all.iter().any(|v| v["id"] == "a") {
                all.insert(0, json!({ "id": "a", "name": "", "av": "" }));
            }
            let after = match f(&mut all, &mut x, &agent) {
                Ok(after) => after,
                Err(why) => {
                    let _ = tx.send(Msg::Failed(why));
                    return;
                }
            };
            let (v, p) = join(&all, &x, addon_now());
            let ok = account::kv_put(&agent, &creds, "viewers", &v.to_string()) && account::kv_put(&agent, &creds, "people", &p.to_string());
            if ok {
                for k in after {
                    api::kv_delete(&agent, &k);
                }
            }
            let _ = tx.send(if ok { Msg::Done(who::profiles(&v.to_string(), &p.to_string(), &name), done) } else { Msg::Failed("Not saved. Try again.".into()) });
        });
    }

    fn list(sv: &Services) -> Vec<Profile> {
        sv.profiles.lock().map(|l| l.clone()).unwrap_or_default()
    }

    fn act(&mut self, sv: &Services) -> Nav {
        let list = Profiles::list(sv);
        let Some(p) = list.get(self.at).cloned() else {
            // "Add a profile".
            self.change(sv, "Profile added. Give it a name.", |all, x, agent| {
                let id = free_slot(all).ok_or("There is room for six profiles.")?;
                // A new person must not inherit a removed profile's history: its documents go first.
                if !OWN.iter().all(|k| api::kv_delete(agent, &format!("{k}_{id}"))) {
                    return Err("The account could not be made ready for a new profile. Try again.".into());
                }
                all.push(json!({ "id": id, "name": "", "av": default_colour(id) }));
                x.insert(id.into(), json!({ "born": addon_now() }));
                Ok(Vec::new())
            });
            return Nav::Stay;
        };
        let id = p.id.clone();
        match self.col {
            0 => self.typing = Some((id, Keyboard::default())),
            1 => {
                let now = format!("#{:02X}{:02X}{:02X}", p.color[0], p.color[1], p.color[2]);
                let next = COLOURS[(COLOURS.iter().position(|c| *c == now).map_or(0, |i| i + 1)) % COLOURS.len()];
                self.change(sv, "Colour changed.", move |all, _, _| {
                    all.iter_mut().filter(|v| v["id"] == id.as_str()).for_each(|v| v["av"] = json!(next));
                    Ok(Vec::new())
                });
            }
            2 if id != "a" => {
                let share = !p.shares;
                self.change(sv, if share { "It uses the first profile's add-ons now." } else { "It keeps add-ons of its own now." }, move |_, x, _| {
                    let e = x.entry(id).or_insert(json!({}));
                    match share {
                        true => e["share"] = json!(1),
                        false => {
                            e.as_object_mut().map(|o| o.remove("share"));
                        }
                    }
                    Ok(Vec::new())
                });
            }
            3 if id != "a" && self.armed.as_ref().is_some_and(|(a, until)| *a == id && sv.now < *until) => {
                self.armed = None;
                if account::viewer().0 == id {
                    account::set_viewer("a", false);
                }
                self.change(sv, "Profile removed.", move |all, x, _| {
                    all.retain(|v| v["id"] != id.as_str());
                    x.remove(&id);
                    // Its documents go once it is off both lists.
                    Ok(OWN.iter().map(|k| format!("{k}_{id}")).collect())
                });
            }
            3 if id != "a" => self.armed = Some((id, sv.now + 4.0)),
            _ => {}
        }
        Nav::Stay
    }
}

fn addon_now() -> f64 {
    crate::addonlist::now_ms()
}

impl Screen for Profiles {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Inherit
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        if let Some((id, keys)) = &mut self.typing {
            match keys.key(b) {
                Typed::Stay => {}
                Typed::Leave => self.typing = None,
                Typed::Done => {
                    let (id, name) = (id.clone(), keys.text.trim().chars().take(24).collect::<String>());
                    self.typing = None;
                    self.change(sv, "Name saved.", move |all, _, _| {
                        all.iter_mut().filter(|v| v["id"] == id.as_str()).for_each(|v| v["name"] = json!(name));
                        Ok(Vec::new())
                    });
                }
            }
            return Nav::Stay;
        }
        let rows = Profiles::list(sv).len() + 1;
        match b {
            Button::Back | Button::Exit => return Nav::Pop,
            Button::Up if self.at > 0 => self.at -= 1,
            Button::Down if self.at + 1 < rows => self.at += 1,
            Button::Left if self.col > 0 => self.col -= 1,
            Button::Right if self.col < 3 => self.col += 1,
            Button::Ok if !self.busy => return self.act(sv),
            _ => {}
        }
        Nav::Stay
    }

    fn update(&mut self, _dt: f32, sv: &Services) -> bool {
        sv.now < self.note.1 || self.busy || self.armed.as_ref().is_some_and(|(_, u)| sv.now < *u)
    }

    fn pump(&mut self, _r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        let Ok(m) = self.rx.try_recv() else { return false };
        self.busy = false;
        match m {
            Msg::Done(list, words) => {
                if let Ok(mut l) = sv.profiles.lock() {
                    *l = list;
                }
                self.note = (words, sv.now + 5.0);
            }
            Msg::Failed(why) => self.note = (why, sv.now + 7.0),
        }
        true
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        theme::header(r, t, s, "Settings \u{b7} Profile", "Profiles");
        theme::draw_facts(r, t, s, LEFT, 122.0, "UP TO SIX \u{b7} EACH HAS ITS OWN HISTORY, MY LIST AND SETTINGS", INK3);
        let list = Profiles::list(sv);
        for i in 0..=list.len().min(MOST - 1) {
            let y = 162.0 + i as f32 * 112.0;
            let here = self.at == i;
            let Some(p) = list.get(i) else {
                if list.len() < MOST {
                    theme::button(r, t, s, LEFT, y + 20.0, "Add a profile", true, here, Some(crate::point::id(1, crate::point::pair(i, 0))));
                }
                break;
            };
            r.rrect(LEFT * s, y * s, (RIGHT - LEFT) * s, 100.0 * s, theme::R * s, if here { [255, 255, 255, 26] } else { theme::LIFT });
            r.rrect((LEFT + 22.0) * s, (y + 18.0) * s, 64.0 * s, 64.0 * s, 32.0 * s, p.color);
            let letter: String = p.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or("?".into());
            let lw = t.width(SEMIBOLD, px(28.0, s), &letter);
            t.draw(r, SEMIBOLD, px(28.0, s), (LEFT + 54.0) * s - lw / 2.0, (y + 60.0) * s, &letter, WHITE);
            let name = if p.name.is_empty() { "Unnamed" } else { p.name.as_str() };
            t.draw(r, MEDIUM, px(theme::BODY, s), (LEFT + 112.0) * s, (y + 46.0) * s, name, INK);
            let line = if p.id == "a" { "The first profile" } else if p.shares { "Uses the first profile's add-ons" } else { "Its own add-ons" };
            theme::draw_facts(r, t, s, LEFT + 112.0, y + 78.0, &line.to_uppercase(), INK3);
            if account::viewer().0 == p.id {
                let w = t.width(crate::text::MONO, px(theme::FACTS, s), "WATCHING NOW") / s;
                theme::chosen_dot(r, s, RIGHT - 46.0 - w, y + 44.0);
                theme::draw_facts(r, t, s, RIGHT - 28.0 - w, y + 50.0, "WATCHING NOW", INK2);
            }
            if !here {
                crate::point::spot(LEFT * s, y * s, (RIGHT - LEFT) * s, 100.0 * s, crate::point::id(BODY, i as u64));
                continue;
            }
            // The row the remote is on: its actions, after the name.
            let armed = self.armed.as_ref().is_some_and(|(a, u)| *a == p.id && sv.now < *u);
            let mut labels = vec!["Rename", "Colour"];
            if p.id != "a" {
                labels.push(if p.shares { "Shared add-ons" } else { "Own add-ons" });
                labels.push(if armed { "Press again to remove" } else { "Remove" });
            }
            let mut x = LEFT + 560.0;
            for (c, label) in labels.iter().enumerate() {
                x += theme::button(r, t, s, x, y + 22.0, label, false, self.col == c, Some(crate::point::id(1, crate::point::pair(i, c)))) + 12.0;
            }
        }
        if let Some((_, keys)) = &self.typing {
            r.fill(0.0, 0.0, 1920.0 * s, 1080.0 * s, [0, 0, 0, 252]);
            crate::point::cover_all(1920.0 * s, 1080.0 * s);
            theme::header(r, t, s, "Profiles", "Name");
            t.draw(r, MEDIUM, px(theme::HEAD, s), LEFT * s, 186.0 * s, if keys.text.is_empty() { "Who is it?" } else { keys.text.as_str() }, if keys.text.is_empty() { INK3 } else { INK });
            r.rrect(LEFT * s, 210.0 * s, 700.0 * s, 2.0 * s, 1.0 * s, theme::accent());
            keys.draw(r, t, s, 530.0, 306.0);
        }
        if sv.now < self.note.1 {
            theme::toast(r, t, s, &self.note.0);
        }
    }

    fn click(&mut self, id: Option<u64>, sv: &Services) -> Nav {
        let Some(id) = id else { return Nav::Stay };
        if let Some(nav) = self.click_body(id, sv) {
            return nav;
        }
        self.hover(id, sv);
        self.key(Button::Ok, sv)
    }

    fn hover(&mut self, id: u64, sv: &Services) -> bool {
        if let Some((_, keys)) = &mut self.typing {
            return keys.point(id);
        }
        if crate::point::zone(id) == BODY {
            let at = crate::point::n(id) as usize;
            let changed = at != self.at && at < Profiles::list(sv).len();
            if changed {
                (self.at, self.col) = (at, 0);
            }
            return changed;
        }
        let (at, col) = crate::point::unpair(crate::point::n(id));
        let n = Profiles::list(sv).len();
        if crate::point::zone(id) != 1 || at > n || col > 3 || (at == n && col > 0) {
            return false;
        }
        let changed = (at, col) != (self.at, self.col);
        (self.at, self.col) = (at, col);
        changed
    }
}

/// A profile's row that is not focused: pointing at it (or clicking it) only brings the remote there.
const BODY: u64 = 2;

impl Profiles {
    /// A click on a row that is not focused only focuses it (its actions are pressed on their own).
    fn click_body(&mut self, id: u64, sv: &Services) -> Option<Nav> {
        (crate::point::zone(id) == BODY).then(|| {
            self.hover(id, sv);
            Nav::Stay
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lists_keep_the_web_players_shape() {
        let viewers = json!({ "at": 1, "list": [{ "id": "a", "name": "Sam", "av": "#E50914" }, { "id": "b", "name": "Guest", "av": "#0A84FF", "lock": { "s": "0a1b2c3d", "h": "10100505" } }] });
        let people = json!({ "at": 1, "list": [{ "id": "d", "name": "Kid", "av": "#BF5AF2" }], "x": { "d": { "pic": "rocket", "share": 1 }, "e": { "born": 5 } } });
        let (mut all, x) = split(&viewers, &people);
        assert_eq!(all.iter().map(|v| v["id"].as_str().unwrap()).collect::<String>(), "abd");
        assert_eq!(free_slot(&all), Some("c"));
        all.push(json!({ "id": "c", "name": "New", "av": "#30D158" }));
        all.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        let (v, p) = join(&all, &x, 9.0);
        // The lock rides along; the first two stay in `viewers`; an extra for a profile that is gone is dropped.
        assert_eq!(v["list"][1]["lock"]["h"], "10100505");
        assert_eq!(p["list"].as_array().unwrap().iter().map(|v| v["id"].as_str().unwrap()).collect::<String>(), "cd");
        assert!(p["x"].get("e").is_none() && p["x"]["d"]["share"] == 1);
        let full: Vec<Value> = ["a", "b", "c", "d", "e", "f"].iter().map(|id| json!({ "id": id })).collect();
        assert_eq!(free_slot(&full), None);
    }
}
