//! Friends (the web player's Library › Friends, on the TV): turned on, the profile is found by its @handle; friends
//! add each other by theirs (an add waits until it is added back), see what the other watched, rated and saved, and
//! recommend titles to each other. What this profile shares is composed here as the web player composes it
//! (`{name, recent, ratings, list}`) and put on the server whenever the page opens.
use crate::account::{self, api};
use crate::addon::Item;
use crate::keys::{Keyboard, Typed};
use crate::render::Renderer;
use crate::sheet::{Pick, Sheet};
use crate::text::{Text, REGULAR, SEMIBOLD};
use crate::theme::{self, INK2, INK3, LEFT};
use crate::ui::{px, Button, Nav, Screen, Services};
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Receiver};

const ROW_H: f32 = 72.0;
const ROW_Y: f32 = 180.0;
const SPOT: u64 = 1;

/// What the page knows of the server's side.
enum State {
    Loading,
    NoProfile,
    Off,
    On { handle: String, friends: Vec<Value>, asks: Vec<Value>, inbox: Vec<Value> },
}

#[derive(Clone, PartialEq)]
enum Row {
    TurnOn,
    Add,
    Ask(usize),
    Inbox(usize),
    ClearInbox,
    Friend(usize),
    TurnOff,
}

enum Got {
    State(State),
    Said(String),
}

pub struct Friends {
    state: State,
    at: usize,
    scroll: f32,
    rx: Option<Receiver<Got>>,
    typing: Option<Keyboard>,
    sheet: Option<(Sheet, Row)>,
    note: (String, f32),
}

/// How a person is named to the server: by @handle, or by the friend code of a group from before profiles.
pub fn friend_ref(f: &Value) -> Value {
    match f["handle"].as_str().filter(|h| !h.is_empty()) {
        Some(h) => json!({ "handle": h }),
        None => json!({ "code": f["code"].as_str().unwrap_or("") }),
    }
}

pub fn label(f: &Value) -> String {
    let (name, handle) = (f["name"].as_str().unwrap_or(""), f["handle"].as_str().unwrap_or(""));
    if !name.is_empty() {
        name.to_string()
    } else if !handle.is_empty() {
        format!("@{handle}")
    } else {
        "A friend".into()
    }
}

/// A title from a friend's (untrusted) shared entry: only what a card needs, a picture only from the web.
pub fn item_of(v: &Value) -> Option<Item> {
    let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let (kind, id, name) = (text("type"), text("id"), text("name"));
    if id.is_empty() || name.is_empty() || !matches!(kind.as_str(), "movie" | "series") {
        return None;
    }
    // an episode stands for its show
    let id = if kind == "series" { crate::addon::series_root(&id) } else { id };
    let poster = Some(text("poster")).filter(|p| p.starts_with("https://") || p.starts_with("http://")).unwrap_or_default();
    Some(Item { id, kind, name, poster, ..Item::default() })
}

/// What this profile shares with its friends, as the web player composes it: the newest twenty titles of its
/// progress (with its stars), sixty ratings, forty of My List.
pub fn compose(name: &str, progress: &Value, library: &Value, ratings: &[Value]) -> Value {
    let mut recent: Vec<&Value> = progress.as_object().map(|o| o.values().filter(|r| r["dismissed"].as_bool() != Some(true) && r["name"].is_string() && r["id"].is_string()).collect()).unwrap_or_default();
    recent.sort_by(|a, b| b["at"].as_f64().unwrap_or(0.0).total_cmp(&a["at"].as_f64().unwrap_or(0.0)));
    let card = |r: &Value| json!({ "type": r["type"], "id": r["id"], "name": r["name"], "poster": r["poster"].as_str().unwrap_or(""), "shape": r["shape"].as_str().unwrap_or("poster") });
    let recent: Vec<Value> = recent.iter().take(20).map(|r| {
        let mut c = card(r);
        c["at"] = r["at"].clone();
        let (kind, id) = (r["type"].as_str().unwrap_or(""), r["id"].as_str().unwrap_or(""));
        let root = if kind == "series" { crate::addon::series_root(id) } else { id.to_string() };
        c["rating"] = json!(crate::ratings::of(kind, &root));
        c
    }).collect();
    let rated: Vec<Value> = ratings.iter().take(60).map(|r| {
        let mut c = card(r);
        (c["rating"], c["at"]) = (r["rating"].clone(), r["at"].clone());
        c
    }).collect();
    let mut list: Vec<&Value> = library.as_object().map(|o| o.values().filter(|r| r["removed"].as_bool() != Some(true) && r["id"].is_string()).collect()).unwrap_or_default();
    list.sort_by(|a, b| b["at"].as_f64().unwrap_or(0.0).total_cmp(&a["at"].as_f64().unwrap_or(0.0)));
    json!({ "name": name, "recent": recent, "ratings": rated, "list": list.iter().take(40).map(|r| card(r)).collect::<Vec<_>>() })
}

/// A friend's titles for their page: what they watched, then rated, then saved, each once.
pub fn titles_of(profile: &Value) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for k in ["recent", "ratings", "list"] {
        for it in profile[k].as_array().into_iter().flatten().filter_map(item_of) {
            if !out.iter().any(|o| o.id == it.id && o.kind == it.kind) {
                out.push(it);
            }
        }
    }
    out
}

fn read(agent: &ureq::Agent) -> State {
    if account::load_creds().is_none() {
        return State::NoProfile;
    }
    let Some(me) = api::get(agent, "/v1/social/me", true) else { return State::Loading };
    if me["on"] != true {
        return State::Off;
    }
    let list = |path: &str, key: &str| api::get(agent, path, true).and_then(|v| v[key].as_array().cloned()).unwrap_or_default();
    State::On { handle: me["handle"].as_str().unwrap_or("").to_string(), friends: list("/v1/social/friends", "friends"), asks: list("/v1/social/asks", "asks"), inbox: list("/v1/social/inbox", "inbox") }
}

impl Friends {
    pub fn new(sv: &Services) -> Friends {
        let mut me = Friends { state: State::Loading, at: 0, scroll: 0.0, rx: None, typing: None, sheet: None, note: (String::new(), 0.0) };
        me.refresh(sv, None, true);
        me
    }

    /// Reads the page again (after `call`, a change, when there is one); `publish` puts this profile's share up first.
    fn refresh(&mut self, sv: &Services, call: Option<(&'static str, &'static str, Value, String)>, publish: bool) {
        let (tx, rx) = channel();
        let agent = sv.agent.clone();
        let share = publish.then(|| {
            let name = account::load_creds().map(|c| c.name).unwrap_or_default();
            let (p, l) = (sv.progress.lock().map(|d| d.clone()).unwrap_or_default(), sv.library.lock().map(|d| d.clone()).unwrap_or_default());
            compose(&name, &p, &l, &crate::ratings::all())
        });
        std::thread::spawn(move || {
            if let Some((method, path, body, done)) = call {
                match api::send(&agent, method, path, &body) {
                    Ok(answer) => {
                        let words = if path == "/v1/social/friend" && answer["pending"] == true { format!("{done} They see your ask in their Friends.") } else { done };
                        let _ = tx.send(Got::Said(words));
                    }
                    Err((404, _)) if path == "/v1/social/friend" => {
                        let _ = tx.send(Got::Said("No one has that @handle.".into()));
                    }
                    Err((409, w)) if w == "friends off" => {
                        let _ = tx.send(Got::Said("They have not turned Friends on yet.".into()));
                    }
                    Err((st, _)) => {
                        let _ = tx.send(Got::Said(format!("That did not work ({st}). Try again.")));
                    }
                }
            }
            if let Some(doc) = share {
                if api::get(&agent, "/v1/social/me", true).is_some_and(|me| me["on"] == true) {
                    let _ = api::send(&agent, "PUT", "/v1/social/profile", &json!({ "v": doc.to_string(), "name": doc["name"] }));
                }
            }
            let _ = tx.send(Got::State(read(&agent)));
        });
        self.rx = Some(rx);
    }

    fn rows(&self) -> Vec<Row> {
        match &self.state {
            State::Off => vec![Row::TurnOn],
            State::On { friends, asks, inbox, .. } => {
                let mut v = vec![Row::Add];
                v.extend((0..asks.len().min(20)).map(Row::Ask));
                if !inbox.is_empty() {
                    v.extend((0..inbox.len().min(10)).map(Row::Inbox));
                    v.push(Row::ClearInbox);
                }
                v.extend((0..friends.len()).map(Row::Friend));
                v.push(Row::TurnOff);
                v
            }
            _ => Vec::new(),
        }
    }

    /// A row's words: what it is, and what it says beside.
    fn words(&self, row: &Row) -> (String, String) {
        let State::On { friends, asks, inbox, handle } = &self.state else {
            return ("Turn on Friends".into(), "Friends find you by your @handle".into());
        };
        match row {
            Row::TurnOn => ("Turn on Friends".into(), String::new()),
            Row::Add => ("Add a friend by @handle".into(), if handle.is_empty() { String::new() } else { format!("You are @{handle}") }),
            Row::Ask(i) => (format!("{} wants to be friends", label(&asks[*i])), "OK: Add back or Dismiss".into()),
            Row::Inbox(i) => {
                // newest first
                let rec = &inbox[inbox.len() - 1 - i];
                let who = rec["f"].as_str().filter(|f| !f.is_empty()).map(str::to_string).or_else(|| rec["h"].as_str().map(|h| format!("@{h}"))).unwrap_or("A friend".into());
                (format!("{who} recommends {}", rec["i"]["name"].as_str().unwrap_or("a title")), rec["n"].as_str().map(|n| format!("\u{201c}{n}\u{201d}")).unwrap_or_default())
            }
            Row::ClearInbox => ("Clear the recommendations".into(), String::new()),
            Row::Friend(i) => {
                let f = &friends[*i];
                let rated = serde_json::from_str::<Value>(f["profile"].as_str().unwrap_or("")).ok().and_then(|p| p["ratings"].as_array().map(|r| r.len())).unwrap_or(0);
                let side = if f["pending"] == true { "Waiting for them to add you back".into() } else { format!("{rated} rated") };
                (format!("{}{}", label(f), f["handle"].as_str().filter(|_| f["name"].as_str().is_some_and(|n| !n.is_empty())).map(|h| format!("  @{h}")).unwrap_or_default()), side)
            }
            Row::TurnOff => ("Turn off Friends".into(), "What you shared leaves the server".into()),
        }
    }

    fn act(&mut self, row: Row, sv: &Services) -> Nav {
        let State::On { friends, asks, inbox, .. } = &self.state else {
            if row == Row::TurnOn {
                let name = account::load_creds().map(|c| c.name).unwrap_or_default();
                self.refresh(sv, Some(("POST", "/v1/social/enable", json!({ "name": name }), "Friends is on. People add you by your @handle.".into())), true);
            }
            return Nav::Stay;
        };
        match row {
            Row::Add => self.typing = Some(Keyboard::default()),
            Row::Ask(i) => {
                let who = label(&asks[i]);
                self.sheet = Some((Sheet::new(&format!("{who} wants to be friends"), "Adding them back is the yes. Dismiss tells them nothing.", vec![("Add back".into(), 1, false), ("Dismiss".into(), 2, true)]), row));
            }
            Row::Inbox(i) => {
                if let Some(item) = item_of(&inbox[inbox.len() - 1 - i]["i"]) {
                    return Nav::Push(Box::new(crate::detail::Detail::new(item, sv)));
                }
            }
            Row::ClearInbox => self.refresh(sv, Some(("POST", "/v1/social/inbox_clear", Value::Null, "Recommendations cleared.".into())), false),
            Row::Friend(i) => {
                let f = &friends[i];
                if f["pending"] == true {
                    self.sheet = Some((Sheet::new(&label(f), "They have not added you back yet.", vec![("Remove".into(), 3, true)]), row));
                } else {
                    self.sheet = Some((Sheet::new(&label(f), "", vec![("What they watch".into(), 4, false), ("Remove friend".into(), 3, true)]), row));
                }
            }
            Row::TurnOff => self.sheet = Some((Sheet::new("Turn off Friends?", "Your friends, asks and what you shared leave the server.", vec![("Turn it off".into(), 5, true)]), row)),
            Row::TurnOn => {}
        }
        Nav::Stay
    }

    fn chose(&mut self, action: u8, row: Row, sv: &Services) -> Nav {
        let State::On { friends, asks, .. } = &self.state else { return Nav::Stay };
        match (action, &row) {
            (1, Row::Ask(i)) => {
                let who = label(&asks[*i]);
                self.refresh(sv, Some(("POST", "/v1/social/friend", friend_ref(&asks[*i]), format!("You and {who} are friends now."))), false);
            }
            (2, Row::Ask(i)) => self.refresh(sv, Some(("POST", "/v1/social/ask_dismiss", friend_ref(&asks[*i]), "Dismissed.".into())), false),
            (3, Row::Friend(i)) => {
                let who = label(&friends[*i]);
                self.refresh(sv, Some(("POST", "/v1/social/unfriend", friend_ref(&friends[*i]), format!("{who} is no longer a friend."))), false);
            }
            (4, Row::Friend(i)) => {
                let f = &friends[*i];
                let profile: Value = serde_json::from_str(f["profile"].as_str().unwrap_or("")).unwrap_or(Value::Null);
                let titles = titles_of(&profile);
                if titles.is_empty() {
                    self.note = ("Nothing shared yet.".into(), 0.0);
                    return Nav::Stay;
                }
                return Nav::Push(Box::new(crate::catalog::Catalog::of_items(&format!("{} watches", label(f)), titles, sv)));
            }
            (5, Row::TurnOff) => self.refresh(sv, Some(("POST", "/v1/social/disable", Value::Null, "Friends is off. What you shared is gone from the server.".into())), false),
            _ => {}
        }
        Nav::Stay
    }
}

impl Screen for Friends {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Here(crate::rail::Entry::Library)
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        if let Some((sheet, row)) = &mut self.sheet {
            let row = row.clone();
            match sheet.key(b) {
                Pick::Stay => {}
                Pick::Closed => self.sheet = None,
                Pick::Chose(a) => {
                    self.sheet = None;
                    return self.chose(a, row, sv);
                }
            }
            return Nav::Stay;
        }
        if let Some(keys) = &mut self.typing {
            match keys.key(b) {
                Typed::Stay => {}
                Typed::Leave => self.typing = None,
                Typed::Done => {
                    let handle = keys.text.trim().trim_start_matches('@').to_lowercase();
                    self.typing = None;
                    if !handle.is_empty() {
                        self.refresh(sv, Some(("POST", "/v1/social/friend", json!({ "handle": handle }), format!("Asked @{handle}."))), false);
                    }
                }
            }
            return Nav::Stay;
        }
        let rows = self.rows();
        match b {
            Button::Back | Button::Exit => return Nav::Pop,
            Button::Left => return Nav::Rail,
            Button::Up if self.at > 0 => self.at -= 1,
            Button::Down if self.at + 1 < rows.len() => self.at += 1,
            Button::Ok if self.rx.is_none() => {
                if let Some(row) = rows.get(self.at).cloned() {
                    return self.act(row, sv);
                }
            }
            _ => {}
        }
        Nav::Stay
    }

    fn update(&mut self, dt: f32, sv: &Services) -> bool {
        let target = (ROW_Y + self.at as f32 * (ROW_H + 10.0) + ROW_H - 1000.0).max(0.0);
        let moving = (self.scroll - target).abs() > 0.5;
        self.scroll += (target - self.scroll) * (dt * 12.0).min(1.0);
        moving || self.rx.is_some() || sv.now < self.note.1
    }

    fn pump(&mut self, _r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        let mut changed = false;
        while let Some(got) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            changed = true;
            match got {
                Got::State(st) => {
                    self.state = st;
                    self.rx = None;
                    self.at = self.at.min(self.rows().len().saturating_sub(1));
                }
                Got::Said(w) => self.note = (w, sv.now + 5.0),
            }
        }
        if self.note.1 == 0.0 && !self.note.0.is_empty() {
            self.note.1 = sv.now + 4.0;
        }
        changed
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        let oy = -self.scroll;
        theme::header(r, t, s, "Library", "Friends");
        let say = match &self.state {
            State::Loading => Some("Loading friends\u{2026}"),
            State::NoProfile => Some("Friends find each other by @handle. Sign in or make a Nebula Profile first: Settings, Profile."),
            State::Off => Some("Turn Friends on and people can add you by your @handle; you see what your friends watch, rate and save, and recommend titles to each other."),
            State::On { .. } => None,
        };
        if let Some(say) = say {
            theme::para(r, t, s, LEFT, 140.0, 1100.0, say, INK2, 3);
        }
        for (i, row) in self.rows().iter().enumerate() {
            let y = ROW_Y + i as f32 * (ROW_H + 10.0) + oy;
            if y < 120.0 || y > 1080.0 {
                continue;
            }
            let (name, side) = self.words(row);
            let (ink, ink2) = theme::row(r, s, LEFT, y, 1300.0, ROW_H, i == self.at && self.typing.is_none());
            let ink = if *row == Row::TurnOff { [255, 105, 97, 255] } else { ink };
            let name = t.ellipsis(SEMIBOLD, px(theme::BODY, s), &name, 820.0 * s, false);
            t.draw(r, SEMIBOLD, px(theme::BODY, s), (LEFT + 28.0) * s, (y + ROW_H / 2.0 + 7.0) * s, &name, ink);
            let side = t.ellipsis(REGULAR, px(theme::SMALL, s), &side, 420.0 * s, false);
            let w = t.width(REGULAR, px(theme::SMALL, s), &side) / s;
            t.draw(r, REGULAR, px(theme::SMALL, s), (LEFT + 1300.0 - 28.0 - w) * s, (y + ROW_H / 2.0 + 6.0) * s, &side, ink2);
            crate::point::spot(LEFT * s, y * s, 1300.0 * s, ROW_H * s, crate::point::id(SPOT, i as u64));
        }
        if let Some(keys) = &self.typing {
            r.rrect(300.0 * s, 200.0 * s, 1000.0 * s, 700.0 * s, theme::R_PANEL * s, [20, 20, 24, 245]);
            crate::point::cover(300.0 * s, 200.0 * s, 1000.0 * s, 700.0 * s);
            let shown = if keys.text.is_empty() { "@handle".to_string() } else { format!("@{}", keys.text.trim_start_matches('@')) };
            t.draw(r, REGULAR, px(26.0, s), 340.0 * s, 260.0 * s, &shown, if keys.text.is_empty() { INK3 } else { theme::INK });
            r.rrect(340.0 * s, 278.0 * s, 860.0 * s, 2.0 * s, 1.0 * s, theme::accent());
            keys.draw(r, t, s, 340.0, 310.0);
        }
        if let Some((sheet, _)) = &self.sheet {
            sheet.draw(r, t, s);
        }
        if sv.now < self.note.1 {
            theme::toast(r, t, s, &self.note.0);
        }
    }

    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        if let Some((sheet, _)) = &mut self.sheet {
            return crate::point::zone(id) == crate::sheet::ZONE && sheet.point(crate::point::n(id));
        }
        if let Some(keys) = &mut self.typing {
            return Keyboard::owns(id) && keys.point(id);
        }
        if crate::point::zone(id) != SPOT {
            return false;
        }
        let n = crate::point::n(id) as usize;
        let changed = n != self.at;
        self.at = n;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against a local cloud (`NEBULA_CLOUD=http://127.0.0.1:3342 NEBULA_DATA_A=<dir> NEBULA_DATA_B=<dir> cargo test --
    /// --ignored live_friends`): two profiles; B asks A, A adds back, A shares and recommends, B reads both, then
    /// removes A.
    #[test]
    #[ignore]
    fn live_friends_ask_add_share_recommend() {
        use crate::nprofile::{run, Done, Form};
        let agent = ureq::Agent::new_with_defaults();
        let (da, db) = (std::env::var("NEBULA_DATA_A").unwrap(), std::env::var("NEBULA_DATA_B").unwrap());
        let be = |dir: &str| std::env::set_var("NEBULA_DATA", dir);
        let tag = crate::progress::now_ms() as u64 % 1_000_000;
        let (ha, hb) = (format!("fa{tag}"), format!("fb{tag}"));
        let v = |xs: &[&str]| xs.iter().map(|x| x.to_string()).collect::<Vec<String>>();
        be(&da);
        assert!(matches!(run(&agent, Form::Create, &v(&[&ha, "Alice", "password1"])), Done::SignedIn { .. }));
        assert!(api::send(&agent, "POST", "/v1/social/enable", &json!({ "name": "Alice" })).is_ok());
        be(&db);
        assert!(matches!(run(&agent, Form::Create, &v(&[&hb, "Bob", "password1"])), Done::SignedIn { .. }));
        assert!(matches!(read(&agent), State::Off));
        assert!(api::send(&agent, "POST", "/v1/social/enable", &json!({ "name": "Bob" })).is_ok());
        assert_eq!(api::send(&agent, "POST", "/v1/social/friend", &json!({ "handle": ha })).unwrap()["pending"].as_bool(), Some(true));
        assert!(matches!(api::send(&agent, "POST", "/v1/social/friend", &json!({ "handle": "nobody_here_x" })), Err((404, _))));
        be(&da);
        let State::On { asks, .. } = read(&agent) else { panic!("on") };
        assert_eq!(asks.len(), 1);
        assert_eq!(label(&asks[0]), "Bob");
        assert!(api::send(&agent, "POST", "/v1/social/friend", &friend_ref(&asks[0])).is_ok());
        let share = compose("Alice", &json!({ "movie:tt1": {"type": "movie", "id": "tt1", "name": "Film", "at": 1} }), &json!({}), &[]);
        assert!(api::send(&agent, "PUT", "/v1/social/profile", &json!({ "v": share.to_string(), "name": "Alice" })).is_ok());
        let mut rec = json!({ "handle": hb });
        rec["item"] = json!({ "type": "movie", "id": "tt2", "name": "Two", "poster": "" });
        assert!(api::send(&agent, "POST", "/v1/social/recommend", &rec).is_ok());
        be(&db);
        let State::On { friends, inbox, asks, .. } = read(&agent) else { panic!("on") };
        assert!(asks.is_empty());
        assert_eq!(friends.len(), 1);
        assert!(friends[0]["pending"] != true);
        let prof: Value = serde_json::from_str(friends[0]["profile"].as_str().unwrap()).unwrap();
        assert_eq!(titles_of(&prof)[0].id, "tt1");
        assert_eq!(inbox[0]["i"]["name"], "Two");
        assert_eq!(inbox[0]["f"], "Alice");
        assert!(api::send(&agent, "POST", "/v1/social/unfriend", &friend_ref(&friends[0])).is_ok());
        let State::On { friends, .. } = read(&agent) else { panic!("on") };
        assert!(friends.is_empty());
    }

    #[test]
    fn a_share_is_composed_and_read_as_the_web_player_does() {
        let progress = json!({
            "series:tt2:1:3": {"type": "series", "id": "tt2:1:3", "name": "Show", "poster": "https://p/s.jpg", "at": 30},
            "movie:tt1": {"type": "movie", "id": "tt1", "name": "Film", "poster": "https://p/f.jpg", "at": 20},
            "movie:tt9": {"type": "movie", "id": "tt9", "dismissed": true, "at": 99}
        });
        let library = json!({ "movie:tt5": {"type": "movie", "id": "tt5", "name": "Saved", "at": 5}, "movie:tt6": {"removed": true, "at": 6} });
        let doc = compose("Me", &progress, &library, &[json!({"type": "movie", "id": "tt7", "name": "Rated", "rating": 4, "at": 7})]);
        assert_eq!(doc["recent"].as_array().unwrap().len(), 2);
        assert_eq!(doc["recent"][0]["id"], "tt2:1:3");
        assert_eq!((doc["ratings"][0]["rating"].as_u64(), doc["list"].as_array().unwrap().len()), (Some(4), 1));
        // read back: an episode stands for its show, each title once, an unsafe picture dropped
        let titles = titles_of(&json!({ "recent": doc["recent"], "ratings": [{"type": "movie", "id": "tt1", "name": "Film", "poster": "javascript:x"}], "list": doc["list"] }));
        assert_eq!(titles.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec!["tt2", "tt1", "tt5"]);
        assert_eq!(item_of(&json!({"type": "movie", "id": "x", "name": "n", "poster": "javascript:x"})).unwrap().poster, "");
        assert_eq!(friend_ref(&json!({"handle": "sam"})), json!({"handle": "sam"}));
        assert_eq!(friend_ref(&json!({"code": "AB12"})), json!({"code": "AB12"}));
    }
}
