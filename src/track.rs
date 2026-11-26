//! Tracking services, as the web player has them (Settings › Playback): Trakt
//! and Simkl connected with a code on another device, MDBList with a key. The
//! connections live in the profile's `track` document, so every device on the
//! profile reports what is watched: started, paused, stopped, with how far.
pub mod connect;

use crate::account;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

pub const TRAKT_API: &str = "https://api.trakt.tv";
pub const SIMKL_API: &str = "https://api.simkl.com";

fn tok(v: &Value) -> String {
    v.as_str().filter(|s| (16..=2048).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._~+/=-".contains(&b))).unwrap_or("").to_string()
}

/// One service's connection: its token, renewal token, when it runs out (ms), whose it is, when it was set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Conn {
    pub a: String,
    pub r: String,
    pub exp: f64,
    pub user: String,
    pub at: f64,
}

/// The document, as the web player cleans it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub trakt: Conn,
    pub simkl: Conn,
    /// MDBList: its key, whose it is, when set.
    pub mdbl: (String, String, f64),
}

impl Doc {
    pub fn from(v: &Value) -> Doc {
        let conn = |x: &Value| {
            let a = tok(&x["a"]);
            let on = !a.is_empty();
            Conn { r: if on { tok(&x["r"]) } else { String::new() }, exp: if on { x["exp"].as_f64().unwrap_or(0.0) } else { 0.0 }, user: if on { x["user"].as_str().unwrap_or("").chars().take(60).collect() } else { String::new() }, at: x["at"].as_f64().unwrap_or(0.0), a }
        };
        let key = v["mdbl"]["key"].as_str().filter(|k| (8..=128).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))).unwrap_or("").to_string();
        let user = if key.is_empty() { String::new() } else { v["mdbl"]["user"].as_str().unwrap_or("").chars().take(60).collect() };
        Doc { trakt: conn(&v["trakt"]), simkl: conn(&v["simkl"]), mdbl: (key, user, v["mdbl"]["at"].as_f64().unwrap_or(0.0)) }
    }

    pub fn to_value(&self) -> Value {
        let conn = |c: &Conn| json!({ "a": c.a, "r": c.r, "exp": c.exp, "user": c.user, "at": c.at });
        json!({ "trakt": conn(&self.trakt), "simkl": conn(&self.simkl), "mdbl": { "key": self.mdbl.0, "user": self.mdbl.1, "at": self.mdbl.2 } })
    }

    /// Each service's connection is its own record: the newer of each wins (a disconnect is a record too).
    pub fn merge(&mut self, theirs: &Doc) {
        if theirs.trakt.at > self.trakt.at {
            self.trakt = theirs.trakt.clone();
        }
        if theirs.simkl.at > self.simkl.at {
            self.simkl = theirs.simkl.clone();
        }
        if theirs.mdbl.2 > self.mdbl.2 {
            self.mdbl = theirs.mdbl.clone();
        }
    }

    pub fn conn(&mut self, svc: &str) -> &mut Conn {
        if svc == "simkl" {
            &mut self.simkl
        } else {
            &mut self.trakt
        }
    }

    pub fn any(&self) -> bool {
        !self.trakt.a.is_empty() || !self.simkl.a.is_empty() || !self.mdbl.0.is_empty()
    }
}

/// The client ids the account service hands out (`/v1/track/config`).
#[derive(Clone, Debug, Default)]
pub struct Config {
    pub trakt: String,
    pub simkl: String,
}

pub fn config(agent: &ureq::Agent) -> Config {
    let id = |v: &Value| v.as_str().filter(|s| (16..=128).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))).unwrap_or("").to_string();
    account::api::get(agent, "/v1/track/config", false).map_or_else(Config::default, |j| Config { trakt: id(&j["trakt"]), simkl: id(&j["simkl"]) })
}

/// The profile's document as the account has it (None when it cannot be read).
pub fn load(agent: &ureq::Agent) -> Option<Doc> {
    let creds = account::load_creds()?;
    match account::kv_read(agent, &creds, &account::vkey("track")) {
        Ok(Some(t)) => serde_json::from_str::<Value>(&t).ok().map(|v| Doc::from(&v)),
        Ok(None) => Some(Doc::default()),
        Err(_) => None,
    }
}

/// Stores a change: the account's copy is read again first and the newer of each record kept.
pub fn store(agent: &ureq::Agent, mine: &Doc) -> bool {
    let Some(creds) = account::load_creds() else { return false };
    let key = account::vkey("track");
    let mut doc = match account::kv_read(agent, &creds, &key) {
        Ok(Some(t)) => serde_json::from_str::<Value>(&t).map(|v| Doc::from(&v)).unwrap_or_default(),
        Ok(None) => Doc::default(),
        Err(_) => return false,
    };
    doc.merge(mine);
    account::kv_put(agent, &creds, &key, &doc.to_value().to_string())
}

/// What a title is to each service, from its id: (Trakt, Simkl, MDBList) bodies.
pub fn item(kind: &str, id: &str) -> (Option<Value>, Option<Value>, Option<Value>) {
    let parts: Vec<&str> = id.split(':').collect();
    let num = |s: &str| s.parse::<u64>().ok();
    let tt = |s: &str| s.starts_with("tt") && (7..=12).contains(&s.len()) && s[2..].bytes().all(|b| b.is_ascii_digit());
    match parts[..] {
        [t] if tt(t) && kind == "movie" => {
            let m = json!({ "movie": { "ids": { "imdb": t } } });
            (Some(m.clone()), Some(m.clone()), Some(m))
        }
        [t, s, e] if tt(t) && num(s).is_some() && num(e).is_some() => {
            let (s, e) = (num(s).unwrap_or(0), num(e).unwrap_or(0));
            let ep = json!({ "show": { "ids": { "imdb": t } }, "episode": { "season": s, "number": e } });
            (Some(ep.clone()), Some(ep), Some(json!({ "show": { "ids": { "imdb": t }, "season": { "number": s, "episode": { "number": e } } } })))
        }
        ["tmdb", t] if num(t).is_some() && kind == "movie" => {
            let n = num(t).unwrap_or(0);
            (Some(json!({ "movie": { "ids": { "tmdb": n } } })), Some(json!({ "movie": { "ids": { "tmdb": t } } })), Some(json!({ "movie": { "ids": { "tmdb": n } } })))
        }
        ["tmdb", t, s, e] if num(t).is_some() && num(s).is_some() && num(e).is_some() => {
            let (n, s, e) = (num(t).unwrap_or(0), num(s).unwrap_or(0), num(e).unwrap_or(0));
            (Some(json!({ "show": { "ids": { "tmdb": n } }, "episode": { "season": s, "number": e } })), Some(json!({ "show": { "ids": { "tmdb": t } }, "episode": { "season": s, "number": e } })), Some(json!({ "show": { "ids": { "tmdb": n }, "season": { "number": s, "episode": { "number": e } } } })))
        }
        ["kitsu", k, e] if num(k).is_some() && num(e).is_some() => (None, Some(json!({ "anime": { "ids": { "kitsu": k } }, "episode": { "number": num(e).unwrap_or(0) } })), None),
        ["kitsu", k] if num(k).is_some() && kind == "movie" => (None, Some(json!({ "movie": { "ids": { "kitsu": k } } })), None),
        _ => (None, None, None),
    }
}

/// A body with the progress (and anything more) added.
pub fn body(item: &Value, pct: f64, more: Option<Value>) -> Value {
    let mut b = item.clone();
    b["progress"] = json!(pct);
    for (k, v) in more.as_ref().and_then(|m| m.as_object()).into_iter().flatten() {
        b[k] = v.clone();
    }
    b
}

/// The token to call `svc` with, renewed with an hour to spare ("" when not connected or not renewable).
fn token(agent: &ureq::Agent, cfg: &Config, doc: &Arc<Mutex<Doc>>, svc: &str) -> String {
    let now = crate::addonlist::now_ms();
    let c = doc.lock().map(|mut d| d.conn(svc).clone()).unwrap_or_default();
    if c.a.is_empty() || c.exp == 0.0 || c.exp - now > 3_600_000.0 || account::read_only() {
        return c.a;
    }
    if c.r.is_empty() {
        return if c.exp > now { c.a } else { String::new() };
    }
    let renewed = if svc == "trakt" {
        account::api::send(agent, "POST", "/v1/trakt/token", &json!({ "refresh_token": c.r })).ok().filter(|j| !tok(&j["access_token"]).is_empty()).map(|j| (tok(&j["access_token"]), tok(&j["refresh_token"]), j["created_at"].as_f64().map_or(now, |c| c * 1000.0) + j["expires_in"].as_f64().unwrap_or(86400.0) * 1000.0))
    } else {
        let form = format!("grant_type=refresh_token&client_id={}&refresh_token={}", cfg.simkl, c.r);
        agent.post(&format!("{SIMKL_API}/oauth2/token?client_id={}&app-name=nebula-player", cfg.simkl)).header("Content-Type", "application/x-www-form-urlencoded").send(form.as_str()).ok().and_then(|mut r| r.body_mut().read_to_vec().ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok())).filter(|j| !tok(&j["access_token"]).is_empty()).map(|j| (tok(&j["access_token"]), tok(&j["refresh_token"]), now + j["expires_in"].as_f64().unwrap_or(604800.0) * 1000.0))
    };
    let Some((a, r, exp)) = renewed else { return if c.exp > now { c.a } else { String::new() } };
    if let Ok(mut d) = doc.lock() {
        let s = d.conn(svc);
        (s.a, s.exp, s.at) = (a.clone(), exp, now);
        if !r.is_empty() {
            s.r = r;
        }
        // At once: the old renewal token is dead now.
        store(agent, &d);
    }
    a
}

/// Says `ev` ("start", "pause", "stop") about `item` at `pct` to every connected service, in the background.
pub fn send(agent: &ureq::Agent, cfg: &Config, doc: &Arc<Mutex<Doc>>, items: &(Option<Value>, Option<Value>, Option<Value>), ev: &str, pct: f64) {
    if account::read_only() {
        crate::log(&format!("read-only run: tracking \"{ev}\" not sent"));
        return;
    }
    let (agent, cfg, doc, items, ev) = (agent.clone(), cfg.clone(), doc.clone(), items.clone(), ev.to_string());
    std::thread::spawn(move || {
        let mdbl = doc.lock().map(|d| d.mdbl.0.clone()).unwrap_or_default();
        // Trakt has no pause of its own: a stop under 80 % is its pause, and it refuses anything under 1 %.
        if let Some(it) = items.0.as_ref().filter(|_| !cfg.trakt.is_empty() && (ev != "pause" || (1.0..80.0).contains(&pct)) && (ev != "stop" || pct >= 1.0)) {
            let t = token(&agent, &cfg, &doc, "trakt");
            if !t.is_empty() {
                let path = if ev == "start" { "start" } else { "stop" };
                let _ = agent.post(&format!("{TRAKT_API}/scrobble/{path}")).header("Content-Type", "application/json").header("trakt-api-version", "2").header("trakt-api-key", &cfg.trakt).header("Authorization", &format!("Bearer {t}")).send(body(it, pct, None).to_string().as_str());
            }
        }
        if let Some(it) = items.1.as_ref().filter(|_| !cfg.simkl.is_empty()) {
            let t = token(&agent, &cfg, &doc, "simkl");
            if !t.is_empty() {
                let _ = agent.post(&format!("{SIMKL_API}/scrobble/{ev}?client_id={}&app-name=nebula-player", cfg.simkl)).header("Content-Type", "application/json").header("Authorization", &format!("Bearer {t}")).send(body(it, pct, None).to_string().as_str());
            }
        }
        if let (Some(it), false) = (items.2.as_ref(), mdbl.is_empty()) {
            let _ = account::api::send(&agent, "POST", "/v1/mdblist/scrobble", &body(it, pct, Some(json!({ "key": mdbl, "event": ev, "app_version": env!("CARGO_PKG_VERSION") }))));
        }
    });
}

/// One play's reports: a change of state is said 1.5 s later, and only when it still differs from the last thing said
/// (a pause tapped away at once, a stall, a jump are not calls).
#[derive(Default)]
pub struct Scrobble {
    pub items: (Option<Value>, Option<Value>, Option<Value>),
    sent: String,
    want: Option<(String, f32)>,
    done: bool,
}

impl Scrobble {
    pub fn new(kind: &str, id: &str) -> Scrobble {
        Scrobble { items: item(kind, id), ..Scrobble::default() }
    }

    fn known(&self) -> bool {
        self.items.0.is_some() || self.items.1.is_some() || self.items.2.is_some()
    }

    pub fn want(&mut self, state: &str, now: f32) {
        if self.known() && !self.done && self.want.as_ref().is_none_or(|w| w.0 != state) {
            self.want = Some((state.to_string(), now));
        }
    }

    /// The call due now, if one is: (event, progress).
    pub fn due(&mut self, now: f32, pct: Option<f64>) -> Option<(String, f64)> {
        let (state, at) = self.want.clone()?;
        if now - at < 1.5 {
            return None;
        }
        self.want = None;
        let pct = pct?;
        (state != self.sent).then(|| {
            self.sent = state.clone();
            (state, pct)
        })
    }

    /// The play is over: the last word, when anything was said about it.
    pub fn stop(&mut self, pct: Option<f64>) -> Option<f64> {
        if self.done {
            return None;
        }
        self.done = true;
        pct.filter(|_| self.sent == "start" || self.sent == "pause")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_named_as_each_service_wants() {
        let (t, s, m) = item("series", "tt0944947:3:9");
        assert_eq!(t.unwrap()["episode"], json!({ "season": 3, "number": 9 }));
        assert_eq!(s.unwrap()["show"]["ids"]["imdb"], "tt0944947");
        assert_eq!(m.unwrap()["show"]["season"]["episode"]["number"], 9);
        assert!(item("movie", "tt0816692").0.is_some());
        assert_eq!(item("series", "kitsu:12:3").1.unwrap()["anime"]["ids"]["kitsu"], "12");
        assert!(item("movie", "yt:abc").0.is_none());
    }

    #[test]
    fn the_newer_record_of_each_service_wins_and_a_change_is_said_once() {
        let mut mine = Doc::from(&json!({ "trakt": { "a": "aaaaaaaaaaaaaaaaaaaa", "at": 5 }, "simkl": { "a": "bbbbbbbbbbbbbbbbbbbb", "at": 9 } }));
        mine.merge(&Doc::from(&json!({ "trakt": { "a": "", "at": 7 }, "simkl": { "a": "cccccccccccccccccccc", "at": 3 } })));
        assert_eq!((mine.trakt.a.as_str(), mine.simkl.a.as_str()), ("", "bbbbbbbbbbbbbbbbbbbb"));
        let mut s = Scrobble::new("movie", "tt0816692");
        s.want("start", 0.0);
        assert_eq!(s.due(1.0, Some(3.0)), None);
        assert_eq!(s.due(1.6, Some(3.0)), Some(("start".into(), 3.0)));
        // A pause tapped away at once says nothing.
        s.want("pause", 2.0);
        s.want("start", 2.5);
        assert_eq!(s.due(4.1, Some(5.0)), None);
        assert_eq!(s.stop(Some(40.0)), Some(40.0));
        assert_eq!(s.stop(Some(41.0)), None);
    }
}
