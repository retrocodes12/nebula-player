//! Watch party, the web player's protocol (v2) on its relay: a host shares
//! what it plays, guests join with a five-letter code and follow the host's
//! play, pause and place; anyone may steer unless the host keeps that to
//! itself. Times are the relay's clock, measured on connecting.
pub mod join;
pub mod ws;

use serde_json::{json, Value};

pub const SEEK: f64 = 1.5;
/// The reaction bar's stock five, the web player's (nebula-player#22).
pub const REACTIONS: [&str; 5] = ["👍", "😂", "❤️", "😮", "🔥"];
/// The picker behind the bar's sixth pill: the web player's 48, in its order. Each fits the relay's 8 UTF-16 units.
pub const REACT_MORE: [&str; 48] = [
    "👍", "👎", "👏", "🙌", "🙏", "💪", "🤝", "👀", "😂", "🤣", "😅", "😊", "😍", "🥰", "😘", "😎",
    "🤩", "🥳", "😮", "😱", "😳", "🤯", "😬", "🤔", "🙄", "😏", "😴", "🥱", "😢", "😭", "😡", "🤬",
    "🤮", "💀", "🤡", "👻", "❤️", "💔", "🔥", "✨", "💯", "🎉", "🍿", "⚽", "🏆", "⭐", "💤", "🙈",
];
/// Reactions are sent no closer together than this (well inside the relay's budget), as on the web.
const REACT_GAP_MS: i64 = 600;

/// The five on the bar: the viewer's own (the `reacts` setting, kept with the web player's, so it follows the
/// profile), else the stock five.
pub fn bar(prefs: &Value) -> Vec<String> {
    match prefs.as_array() {
        Some(a) if a.len() == 5 && a.iter().all(|e| e.as_str().is_some_and(valid)) => a.iter().map(|e| e.as_str().unwrap_or("").to_string()).collect(),
        _ => REACTIONS.iter().map(|e| e.to_string()).collect(),
    }
}

/// One emoji the relay passes: short, no letters, digits, spaces or controls.
pub fn valid(e: &str) -> bool {
    !e.is_empty() && e.encode_utf16().count() <= 8 && e.chars().all(|c| !c.is_ascii() && !c.is_whitespace() && !c.is_control())
}
pub const HEARTBEAT: f64 = 4.0;
const FALLBACK: &str = "wss://play.rifflehq.in/party/ws";

fn now_ms() -> i64 {
    crate::addonlist::now_ms() as i64
}

/// The relay's address: `NEBULA_PARTY` for development, else the site's `party.json`, else the known one.
pub fn server(agent: &ureq::Agent) -> String {
    if let Ok(v) = std::env::var("NEBULA_PARTY") {
        return v;
    }
    crate::addon::get_json(agent, &format!("{}/party.json", crate::account::SITE)).and_then(|j| j["server"].as_str().filter(|s| s.starts_with("wss://") || s.starts_with("ws://")).map(str::to_string)).unwrap_or_else(|| FALLBACK.into())
}

/// The newest state anyone sent: playing, the place (seconds; behind the live edge on a live stream), when (relay ms).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub playing: bool,
    pub pos: f64,
    pub live: bool,
    pub rate: f64,
    pub at: i64,
    pub seq: i64,
    pub by: String,
    pub name: String,
}

impl State {
    pub fn from(v: &Value) -> State {
        State { playing: v["playing"] == true, pos: v["pos"].as_f64().unwrap_or(0.0), live: v["live"] == true, rate: v["rate"].as_f64().unwrap_or(1.0), at: v["at"].as_i64().unwrap_or(0), seq: v["seq"].as_i64().unwrap_or(0), by: v["by"].as_str().unwrap_or("").into(), name: v["name"].as_str().unwrap_or("").into() }
    }

    /// Where the party is at relay time `now`.
    pub fn expect(&self, now: i64) -> f64 {
        if self.playing { self.pos + (now - self.at).max(0) as f64 / 1000.0 * self.rate } else { self.pos }
    }

    /// What changed, as the other apps say it ("Sam paused", "Sam skipped to 12:04").
    pub fn notice(prev: &State, s: &State) -> Option<String> {
        if s.name.is_empty() || prev.live != s.live {
            return None;
        }
        if prev.playing != s.playing {
            return Some(format!("{} {}", s.name, if s.playing { "resumed" } else { "paused" }));
        }
        (!s.live && (s.pos - prev.expect(s.at)).abs() > 2.0).then(|| format!("{} skipped to {}", s.name, crate::player::clock((s.pos * 1000.0) as i64)))
    }
}

/// Someone in the party: the relay's id, their name, whether they host, what they are doing (loading, buffering,
/// ready, behind, away, choosing).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub host: bool,
    pub s: String,
}

impl Member {
    fn of(v: &Value) -> Member {
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        Member { id: text("id"), name: text("name"), host: v["host"] == true, s: text("s") }
    }

    /// The status in words, as the web player's member list says it.
    pub fn doing(&self) -> &'static str {
        match self.s.as_str() {
            "loading" => "Loading",
            "buffering" => "Buffering",
            "behind" => "Catching up",
            "away" => "Away",
            "choosing" => "Choosing a stream",
            _ => "Watching",
        }
    }
}

/// A chat message: who sent it (their id, their name) and what they said.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub by: String,
    pub name: String,
    pub text: String,
}

/// The chat the party keeps (the relay keeps the same number for whoever joins).
const CHAT_KEEP: usize = 50;

fn members_of(v: &Value) -> Vec<Member> {
    v.as_array().into_iter().flatten().map(Member::of).collect()
}

fn said_of(v: &Value) -> Option<Said> {
    let text = v["text"].as_str().filter(|t| !t.trim().is_empty())?;
    Some(Said { by: v["by"].as_str().unwrap_or("").into(), name: v["name"].as_str().unwrap_or("Guest").into(), text: text.into() })
}

/// What happened since the last look.
#[derive(Debug, PartialEq)]
pub enum Event {
    /// In a party: its code, whether this device hosts it.
    In(String, bool),
    /// Someone else's play, pause or jump.
    Moved(State),
    /// The host switched to another stream (its wire description).
    Stream(Value),
    /// Someone sent a reaction: the emoji and their name.
    React(String, String),
    /// Someone else said something in the chat: their name and the words.
    Chat(String, String),
    Members(usize),
    Notice(String),
    Ended(String),
}

pub struct Party {
    sock: ws::Socket,
    hello: Option<Value>,
    hello_at: i64,
    pub code: String,
    pub host: bool,
    pub count: usize,
    pub state: State,
    /// The stream the party is watching, as the relay holds it.
    pub stream: Option<Value>,
    /// Relay time minus this device's, from the quickest round trip.
    off: i64,
    rtt: i64,
    last_sent: i64,
    last_react: i64,
    pub over: bool,
    /// This TV in the party (the relay's id for it), everyone in it, the chat, whether only the host steers.
    pub me: String,
    pub members: Vec<Member>,
    pub chat: Vec<Said>,
    pub host_only: bool,
    /// What this TV last told the party it is doing.
    status: String,
}

impl Party {
    fn open(agent: &ureq::Agent, hello: Value) -> Option<Party> {
        if crate::account::read_only() {
            crate::log("read-only run: no watch party");
            return None;
        }
        let sock = ws::connect(&server(agent));
        let _ = sock.out.send(json!({ "t": "clock", "c": now_ms() }).to_string());
        Some(Party { sock, hello: Some(hello), hello_at: now_ms() + 1200, code: String::new(), host: false, count: 1, state: State::default(), stream: None, off: 0, rtt: -1, last_sent: 0, last_react: 0, over: false, me: String::new(), members: Vec::new(), chat: Vec::new(), host_only: false, status: String::new() })
    }

    /// Starts a party around `stream` (its wire description: title, address, subtitles, the title's id).
    pub fn create(agent: &ureq::Agent, name: &str, stream: Value) -> Option<Party> {
        Party::open(agent, json!({ "t": "create", "name": name, "stream": stream, "v": 2 }))
    }

    pub fn join(agent: &ureq::Agent, name: &str, code: &str) -> Option<Party> {
        Party::open(agent, json!({ "t": "join", "code": code.trim().to_uppercase(), "name": name, "v": 2 }))
    }

    fn send(&self, v: Value) {
        let _ = self.sock.out.send(v.to_string());
    }

    /// The relay's clock now.
    pub fn now(&self) -> i64 {
        now_ms() + self.off
    }

    /// Says this device's play: at once for a press, `heartbeat` for the host's regular word.
    pub fn say(&mut self, playing: bool, pos: f64, live: bool, heartbeat: bool) {
        if self.code.is_empty() || self.over {
            return;
        }
        let mut m = json!({ "t": "state", "playing": playing, "pos": pos.max(0.0), "live": live, "rate": 1 });
        if heartbeat {
            (m["hb"], m["base"]) = (json!(true), json!(self.state.seq));
        }
        self.last_sent = now_ms();
        self.send(m);
    }

    /// Whether the host's regular word is due.
    pub fn beat_due(&self) -> bool {
        self.host && !self.code.is_empty() && (now_ms() - self.last_sent) as f64 > HEARTBEAT * 1000.0
    }

    /// The host moves the party to another stream.
    pub fn switch(&mut self, stream: Value) {
        if self.host {
            self.stream = Some(stream.clone());
            self.send(json!({ "t": "stream", "stream": stream }));
        }
    }

    /// Sends a reaction to the others. False when it is not sent: no party yet, not an emoji, or too soon after the last.
    pub fn react(&mut self, emoji: &str) -> bool {
        if self.code.is_empty() || self.over || !valid(emoji) || now_ms() - self.last_react < REACT_GAP_MS {
            return false;
        }
        self.last_react = now_ms();
        self.send(json!({ "t": "react", "emoji": emoji }));
        true
    }

    /// Says something in the chat.
    pub fn say_chat(&mut self, text: &str) -> bool {
        let text = text.trim();
        if self.code.is_empty() || self.over || text.is_empty() {
            return false;
        }
        self.send(json!({ "t": "chat", "text": text.chars().take(200).collect::<String>(), "cid": format!("tv{}", now_ms()) }));
        true
    }

    /// Tells the others what this TV is doing (loading, buffering, ready…), when that changed.
    pub fn status(&mut self, s: &str) {
        if self.code.is_empty() || self.over || self.status == s {
            return;
        }
        self.status = s.to_string();
        self.send(json!({ "t": "status", "s": s }));
    }

    /// The host: only the host steers play, pause and place (true), or everyone does.
    pub fn set_host_only(&mut self, on: bool) {
        if self.host {
            self.send(json!({ "t": "hostonly", "on": on }));
        }
    }

    /// The host takes someone out of the party.
    pub fn remove(&mut self, id: &str) {
        if self.host && id != self.me {
            self.send(json!({ "t": "kick", "id": id }));
        }
    }

    /// The host ends the party for everyone.
    pub fn end_all(&mut self) {
        if self.host {
            self.send(json!({ "t": "endall" }));
            self.over = true;
        }
    }

    pub fn leave(&mut self) {
        self.send(json!({ "t": "leave" }));
        self.over = true;
    }

    pub fn poll(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        // The hello goes once the relay's clock answered (it speaks v2), or after a moment regardless.
        if self.hello.is_some() && (self.rtt >= 0 || now_ms() >= self.hello_at) {
            if let Some(h) = self.hello.take() {
                self.send(h);
            }
        }
        while let Ok(msg) = self.sock.inbox.try_recv() {
            let Some(text) = msg else {
                if !self.over {
                    self.over = true;
                    out.push(Event::Ended("The watch party connection was lost.".into()));
                }
                break;
            };
            let m: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            match m["t"].as_str().unwrap_or("") {
                "clock" => {
                    let (sent, server, now) = (m["c"].as_i64().unwrap_or(0), m["s"].as_i64().unwrap_or(0), now_ms());
                    let r = (now - sent).max(0);
                    if sent > 0 && server > 0 && (self.rtt < 0 || r <= self.rtt) {
                        (self.rtt, self.off) = (r, server + r / 2 - now);
                    }
                }
                "created" | "joined" => {
                    (self.code, self.host) = (m["code"].as_str().unwrap_or("").into(), m["t"] == "created" || m["host"] == true);
                    if m["stream"].is_object() {
                        self.stream = Some(m["stream"].clone());
                    }
                    if m["state"].is_object() {
                        self.state = State::from(&m["state"]);
                    }
                    self.count = m["count"].as_u64().unwrap_or(1) as usize;
                    (self.me, self.host_only) = (m["id"].as_str().unwrap_or("").into(), m["hostOnly"] == true);
                    self.members = members_of(&m["members"]);
                    self.chat = m["chat"].as_array().into_iter().flatten().filter_map(said_of).collect();
                    crate::log(&format!("party: {} {} ({} watching)", if self.host { "hosting" } else { "joined" }, self.code, self.count));
                    out.push(Event::In(self.code.clone(), self.host));
                    if m["t"] == "joined" && m["state"].is_object() {
                        out.push(Event::Moved(self.state.clone()));
                    }
                }
                "state" => {
                    let s = State::from(&m);
                    if let Some(n) = State::notice(&self.state, &s) {
                        out.push(Event::Notice(n));
                    }
                    self.state = s.clone();
                    out.push(Event::Moved(s));
                }
                "stated" => {
                    (self.state.seq, self.state.at) = (m["seq"].as_i64().unwrap_or(self.state.seq), m["at"].as_i64().unwrap_or(self.state.at));
                }
                "stream" => {
                    self.stream = Some(m["stream"].clone());
                    out.push(Event::Stream(m["stream"].clone()));
                }
                "react" => {
                    if let Some(e) = m["emoji"].as_str().filter(|e| valid(e)) {
                        out.push(Event::React(e.to_string(), m["name"].as_str().unwrap_or("").chars().take(40).collect()));
                    }
                }
                "chat" => {
                    if let Some(said) = said_of(&m) {
                        if said.by != self.me {
                            out.push(Event::Chat(said.name.clone(), said.text.clone()));
                        }
                        self.chat.push(said);
                        let over = self.chat.len().saturating_sub(CHAT_KEEP);
                        self.chat.drain(..over);
                    }
                }
                "room" => {
                    self.host_only = m["hostOnly"] == true;
                    out.push(Event::Notice(if self.host_only { "Only the host controls playback now." } else { "Everyone can control playback now." }.into()));
                }
                "peers" => {
                    if m["members"].is_array() {
                        self.members = members_of(&m["members"]);
                    }
                    self.count = m["count"].as_u64().unwrap_or(self.count as u64) as usize;
                    out.push(Event::Members(self.count));
                }
                // The host left and this device was the longest here: it hosts now.
                "host" => {
                    self.host = true;
                    out.push(Event::Notice("You are the host now.".into()));
                }
                "end" => {
                    self.over = true;
                    out.push(Event::Ended(m["reason"].as_str().or(m["message"].as_str()).unwrap_or("The watch party ended.").into()));
                }
                "error" => {
                    let why = m["message"].as_str().unwrap_or("The watch party had a problem.").to_string();
                    if self.code.is_empty() {
                        self.over = true;
                        out.push(Event::Ended(why));
                    } else {
                        out.push(Event::Notice(why));
                    }
                }
                _ => {}
            }
        }
        out
    }
}

impl Drop for Party {
    fn drop(&mut self) {
        if !self.over {
            self.send(json!({ "t": "leave" }));
        }
    }
}

/// What the party is told about a play: the title and, when it can be shared, the address, its keys and its
/// subtitles. `share` false (Settings › Share my stream off): the address (and any key in it) stays here, for a title
/// the others can look up.
pub fn describe(play: &crate::play::Play, share: bool) -> Option<Value> {
    let url = &play.url;
    // A file from this network, or a stream made by this app, cannot be opened by the others.
    let host = url.split("://").nth(1).unwrap_or("").split(['/', ':']).next().unwrap_or("");
    if !(url.starts_with("http://") || url.starts_with("https://")) || crate::pc::lan(host) || host == "127.0.0.1" || host == "localhost" {
        return None;
    }
    let mut d = json!({ "title": play.title, "name": play.watch.name });
    let titled = !play.watch.kind.is_empty() && !play.watch.id.is_empty();
    if titled {
        (d["type"], d["id"]) = (json!(play.watch.kind), json!(play.watch.id));
    }
    if !play.sig.file.is_empty() {
        d["file"] = json!(play.sig.file.chars().take(300).collect::<String>());
    }
    if !share && titled {
        d["share"] = json!(false);
        return Some(d);
    }
    d["url"] = json!(url);
    if !play.keys.is_empty() {
        d["keys"] = Value::Object(play.keys.iter().map(|(k, v)| (k.clone(), json!(v))).collect());
    }
    if !play.watch.poster.is_empty() {
        d["poster"] = json!(play.watch.poster);
    }
    if !play.subs.is_empty() {
        d["subs"] = Value::Array(play.subs.iter().map(|(lang, u)| json!({ "url": u, "lang": lang })).collect());
    }
    Some(d)
}

/// A play from what the party watches (None when it names no address this device can open).
pub fn play_of(d: &Value) -> Option<crate::play::Play> {
    let url = d["url"].as_str().filter(|u| u.starts_with("http://") || u.starts_with("https://"))?;
    let watch = crate::progress::Watch { kind: d["type"].as_str().unwrap_or("").into(), id: d["id"].as_str().unwrap_or("").into(), name: d["name"].as_str().or(d["title"].as_str()).unwrap_or("Watch party").into(), poster: d["poster"].as_str().unwrap_or("").into(), back: String::new() };
    let subs = d["subs"].as_array().into_iter().flatten().filter_map(|s| Some((s["lang"].as_str().unwrap_or("").to_string(), s["url"].as_str().filter(|u| u.starts_with("http"))?.to_string()))).collect();
    let stream = crate::addon::Stream { url: url.into(), subs, ..Default::default() };
    Some(crate::play::Play::new(watch, "", &stream, "Watch party", "", None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_party_is_followed_by_its_clock() {
        let s = State { playing: true, pos: 100.0, rate: 1.0, at: 10_000, name: "Sam".into(), ..State::default() };
        assert_eq!(s.expect(12_500), 102.5);
        let paused = State { playing: false, ..s.clone() };
        assert_eq!(State::notice(&s, &paused).as_deref(), Some("Sam paused"));
        let jumped = State { pos: 400.0, at: 11_000, ..s.clone() };
        assert_eq!(State::notice(&s, &jumped).as_deref(), Some("Sam skipped to 6:40"));
    }

    /// Against a real relay (`NEBULA_PARTY=ws://127.0.0.1:10000/ws cargo test -- --ignored live_party`): a host and a
    /// guest, chat both ways, Only I control, and the host taking the guest out.
    #[test]
    #[ignore]
    fn live_party_members_chat_and_host_controls() {
        let agent = ureq::Agent::new_with_defaults();
        let wait = |p: &mut Party, mut done: Box<dyn FnMut(&Party, &[Event]) -> bool>| {
            for _ in 0..100 {
                let ev = p.poll();
                if done(p, &ev) {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            false
        };
        let mut host = Party::create(&agent, "Host", json!({ "title": "Film", "url": "https://x.test/f.mp4" })).unwrap();
        assert!(wait(&mut host, Box::new(|p, _| !p.code.is_empty())), "created");
        let code = host.code.clone();
        let mut guest = Party::join(&agent, "Guest", &code).unwrap();
        assert!(wait(&mut guest, Box::new(|p, _| !p.code.is_empty() && !p.me.is_empty())), "joined");
        assert!(wait(&mut host, Box::new(|p, _| p.members.len() == 2)), "the host sees two");
        assert!(guest.say_chat("hello"));
        assert!(wait(&mut host, Box::new(|_, ev| ev.iter().any(|e| *e == Event::Chat("Guest".into(), "hello".into())))), "chat reaches the host");
        assert!(wait(&mut guest, Box::new(|p, _| p.chat.iter().any(|c| c.text == "hello"))), "and comes back to its sender");
        guest.status("buffering");
        assert!(wait(&mut host, Box::new(|p, _| p.members.iter().any(|m| m.name == "Guest" && m.doing() == "Buffering"))), "status");
        host.set_host_only(true);
        assert!(wait(&mut guest, Box::new(|p, _| p.host_only)), "only the host steers");
        let gid = guest.me.clone();
        host.remove(&gid);
        assert!(wait(&mut guest, Box::new(|p, _| p.over)), "the guest is taken out");
        host.end_all();
    }

    #[test]
    fn members_and_chat_read_as_the_relay_sends_them() {
        let m = members_of(&json!([{ "id": "a", "name": "Sam", "host": true, "s": "ready" }, { "id": "b", "name": "Lee", "s": "buffering" }]));
        assert_eq!(m.len(), 2);
        assert!(m[0].host && !m[1].host);
        assert_eq!((m[0].doing(), m[1].doing()), ("Watching", "Buffering"));
        let s = said_of(&json!({ "t": "chat", "id": 3, "by": "b", "name": "Lee", "text": "hi" })).unwrap();
        assert_eq!((s.by.as_str(), s.name.as_str(), s.text.as_str()), ("b", "Lee", "hi"));
        assert!(said_of(&json!({ "text": "  " })).is_none());
    }

    #[test]
    fn the_reaction_bar_is_the_viewers_own_or_the_stock_five() {
        assert_eq!(bar(&Value::Null), REACTIONS.to_vec());
        let own = json!(["👍", "😂", "🔥", "🦄", "🔥"]);
        assert_eq!(bar(&own)[3], "🦄");
        assert_eq!(bar(&json!(["👍", "abc", "🔥", "🔥", "🔥"])), REACTIONS.to_vec());
        assert!(REACT_MORE.iter().chain(REACTIONS.iter()).all(|e| valid(e)));
        assert!(!valid("") && !valid("ok") && !valid("👍 👍"));
    }
}
