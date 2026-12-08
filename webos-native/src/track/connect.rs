//! Connecting Trakt or Simkl with a code: the service gives a short code and a
//! page, the viewer types the code there (or scans it), and this page asks
//! every few seconds until the service says yes. Nothing is typed on the TV.
use super::{config, store, Config, Doc, SIMKL_API, TRAKT_API};
use crate::account;
use crate::render::{Renderer, WHITE};
use crate::signin::{draw_qr, qr_modules};
use crate::text::{Text, MONO};
use crate::ui::{px, Button, Nav, Screen, Services, CONTENT_X, INK_DIM};
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

enum Msg {
    /// The page, the code to type there, the address that has the code in it.
    Code(String, String, String),
    Connected(String),
    Said(String),
    State(Option<Doc>),
}

pub struct Connect {
    svc: &'static str,
    name: &'static str,
    doc: Option<Doc>,
    code: Option<(String, String, Option<(usize, Vec<bool>)>)>,
    note: String,
    rx: Receiver<Msg>,
    stop: Sender<()>,
    armed: f32,
    tx: Sender<Msg>,
}

fn form(agent: &ureq::Agent, url: &str, body: &str) -> Option<(u16, Value)> {
    let mut r = agent.post(url).config().http_status_as_error(false).build().header("Content-Type", "application/x-www-form-urlencoded").send(body).ok()?;
    Some((r.status().as_u16(), r.body_mut().read_to_vec().ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or(Value::Null)))
}

fn post_json(agent: &ureq::Agent, url: &str, body: &Value, cfg: &Config) -> Option<(u16, Value)> {
    let mut r = agent.post(url).config().http_status_as_error(false).build().header("Content-Type", "application/json").header("trakt-api-version", "2").header("trakt-api-key", &cfg.trakt).send(body.to_string().as_str()).ok()?;
    Some((r.status().as_u16(), r.body_mut().read_to_vec().ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or(Value::Null)))
}

/// Asks for a code, then for the tokens until they come, the code runs out or the page closes.
fn run(svc: &'static str, agent: ureq::Agent, tx: Sender<Msg>, stop: Receiver<()>) {
    let cfg = config(&agent);
    let id = if svc == "trakt" { &cfg.trakt } else { &cfg.simkl };
    let name = if svc == "trakt" { "Trakt" } else { "Simkl" };
    if id.is_empty() {
        let _ = tx.send(Msg::Said(format!("{name} is not available right now.")));
        return;
    }
    let q = format!("?client_id={}&app-name=nebula-player&app-version={}", cfg.simkl, env!("CARGO_PKG_VERSION"));
    let asked = if svc == "trakt" { post_json(&agent, &format!("{TRAKT_API}/oauth/device/code"), &json!({ "client_id": cfg.trakt }), &cfg) } else { form(&agent, &format!("{SIMKL_API}/oauth2/device{q}"), &format!("client_id={}&scope=media%3Aread%20media%3Awrite", cfg.simkl)) };
    let Some((200, j)) = asked else {
        let _ = tx.send(Msg::Said(format!("{name} did not answer. Try again in a moment.")));
        return;
    };
    let (code, user, page) = (j["device_code"].as_str().unwrap_or(""), j["user_code"].as_str().unwrap_or(""), j["verification_url"].as_str().or(j["verification_uri"].as_str()).unwrap_or(""));
    if code.is_empty() || user.is_empty() || !page.starts_with("https://") {
        let _ = tx.send(Msg::Said(format!("{name} did not answer. Try again in a moment.")));
        return;
    }
    let full = j["verification_uri_complete"].as_str().filter(|u| u.starts_with("https://")).map(str::to_string).unwrap_or_else(|| if svc == "trakt" { format!("{}/{user}", page.trim_end_matches('/')) } else { page.to_string() });
    let _ = tx.send(Msg::Code(page.to_string(), user.chars().take(16).collect(), full));
    let mut every = j["interval"].as_u64().unwrap_or(5).clamp(5, 30);
    let until = std::time::Instant::now() + Duration::from_secs(j["expires_in"].as_u64().unwrap_or(600).clamp(60, 900));
    while std::time::Instant::now() < until {
        if stop.recv_timeout(Duration::from_secs(every)) != Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            return;
        }
        let now = crate::addonlist::now_ms();
        let got = if svc == "trakt" {
            match account::api::send(&agent, "POST", "/v1/trakt/token", &json!({ "device_code": code })) {
                Ok(j) if j["access_token"].is_string() => Some((j["access_token"].as_str().unwrap_or("").to_string(), j["refresh_token"].as_str().unwrap_or("").to_string(), j["created_at"].as_f64().map_or(now, |c| c * 1000.0) + j["expires_in"].as_f64().unwrap_or(86400.0) * 1000.0)),
                Ok(j) => {
                    if j["slow"] == true {
                        every += 5;
                    }
                    None
                }
                Err((410, _)) => {
                    let _ = tx.send(Msg::Said("That code ran out. Connect again for a new one.".into()));
                    return;
                }
                Err(_) => None,
            }
        } else {
            match form(&agent, &format!("{SIMKL_API}/oauth2/token{q}"), &format!("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code&client_id={}&device_code={code}", cfg.simkl)) {
                Some((200, j)) if j["access_token"].is_string() => Some((j["access_token"].as_str().unwrap_or("").to_string(), j["refresh_token"].as_str().unwrap_or("").to_string(), now + j["expires_in"].as_f64().unwrap_or(604800.0) * 1000.0)),
                Some((_, j)) if j["error"] == "slow_down" => {
                    every += 5;
                    None
                }
                Some((_, j)) if j["error"] == "expired_token" => {
                    let _ = tx.send(Msg::Said("That code ran out. Connect again for a new one.".into()));
                    return;
                }
                _ => None,
            }
        };
        let Some((a, r, exp)) = got else { continue };
        // The account's name, for the row (the connection works without it).
        let who = agent.get(&format!("{}/users/settings", if svc == "trakt" { TRAKT_API } else { SIMKL_API })).header("Authorization", &format!("Bearer {a}")).header("trakt-api-version", "2").header("trakt-api-key", &cfg.trakt).header("simkl-api-key", &cfg.simkl).call().ok().and_then(|mut r| r.body_mut().read_to_vec().ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()));
        let user = who.as_ref().and_then(|w| w["user"]["username"].as_str().or(w["user"]["name"].as_str()).or(w["account"]["name"].as_str())).unwrap_or("").chars().take(60).collect::<String>();
        let mut doc = Doc::default();
        *doc.conn(svc) = super::Conn { a, r, exp, user: user.clone(), at: now };
        let _ = tx.send(if store(&agent, &doc) { Msg::Connected(user) } else { Msg::Said("Connected, but it could not be saved to your profile. Try again.".into()) });
        return;
    }
    let _ = tx.send(Msg::Said("That code ran out. Connect again for a new one.".into()));
}

impl Connect {
    pub fn new(svc: &'static str, sv: &Services) -> Connect {
        let (tx, rx) = channel();
        let (stop, _) = channel();
        let name = if svc == "trakt" { "Trakt" } else { "Simkl" };
        let me = Connect { svc, name, doc: None, code: None, note: String::new(), rx, stop, armed: 0.0, tx };
        me.refresh(sv);
        me
    }

    fn refresh(&self, sv: &Services) {
        let (agent, tx) = (sv.agent.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::State(super::load(&agent)));
        });
    }

    fn connected(&self) -> Option<&super::Conn> {
        self.doc.as_ref().map(|d| if self.svc == "simkl" { &d.simkl } else { &d.trakt }).filter(|c| !c.a.is_empty())
    }

    fn start(&mut self, sv: &Services) {
        if account::load_creds().is_none() {
            self.note = "Sign in first. The connection lives on your profile.".into();
            return;
        }
        let (stop, stopped) = channel();
        self.stop = stop;
        let (agent, tx, svc) = (sv.agent.clone(), self.tx.clone(), self.svc);
        self.note = format!("Asking {} for a code\u{2026}", self.name);
        std::thread::spawn(move || run(svc, agent, tx, stopped));
    }
}

impl Drop for Connect {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}

impl Screen for Connect {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Inherit
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        match b {
            Button::Back | Button::Exit => return Nav::Pop,
            Button::Ok if self.code.is_some() => {
                let _ = self.stop.send(());
                (self.code, self.note) = (None, String::new());
            }
            Button::Ok if self.connected().is_some() && sv.now < self.armed => {
                let mut doc = Doc::default();
                doc.conn(self.svc).at = crate::addonlist::now_ms();
                let (agent, tx, name) = (sv.agent.clone(), self.tx.clone(), self.name);
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Said(if store(&agent, &doc) { format!("{name} disconnected.") } else { "Not saved. Try again.".into() }));
                });
                self.armed = 0.0;
            }
            Button::Ok if self.connected().is_some() => self.armed = sv.now + 4.0,
            Button::Ok => self.start(sv),
            _ => {}
        }
        Nav::Stay
    }

    fn update(&mut self, _dt: f32, sv: &Services) -> bool {
        sv.now < self.armed || self.code.is_some()
    }

    fn pump(&mut self, _r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        let Ok(m) = self.rx.try_recv() else { return false };
        match m {
            Msg::Code(page, user, full) => {
                self.code = Some((page.trim_start_matches("https://").to_string(), user, qr_modules(&full)));
                self.note.clear();
            }
            Msg::Connected(user) => {
                self.code = None;
                self.note = format!("Connected{}.", if user.is_empty() { String::new() } else { format!(" as {user}") });
                self.refresh(sv);
            }
            Msg::Said(words) => {
                (self.code, self.note) = (None, words);
                self.refresh(sv);
            }
            Msg::State(doc) => self.doc = doc,
        }
        true
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        crate::theme::header(r, t, s, "Settings \u{b7} Playback", self.name);
        let words = match (&self.code, self.connected()) {
            (Some((page, _, _)), _) => format!("On a phone or computer, open {page} and type this code, or scan it"),
            (None, Some(c)) => format!("Connected{} \u{b7} The films and episodes you watch are added to your {} history \u{b7} Every device on this profile reports", if c.user.is_empty() { String::new() } else { format!(" as {}", c.user) }, self.name),
            _ => format!("Adds the films and episodes you watch to your {} history \u{b7} Sign in with a code, nothing is typed here", self.name),
        };
        crate::theme::para(r, t, s, CONTENT_X, 146.0, 1000.0, &words, INK_DIM, 4);
        let y = 286.0;
        match (&self.code, self.connected()) {
            (Some((_, user, qr)), _) => {
                t.draw(r, MONO, px(64.0, s), CONTENT_X * s, (y + 60.0) * s, user, WHITE);
                crate::theme::button(r, t, s, CONTENT_X, y + 110.0, "Cancel", false, true, Some(crate::point::id(1, 0)));
                if let Some(qr) = qr {
                    draw_qr(r, s, qr, 1300.0, 126.0, 420.0);
                }
            }
            (None, Some(_)) => {
                crate::theme::button(r, t, s, CONTENT_X, y, if sv.now < self.armed { "Press again to disconnect" } else { "Disconnect" }, false, true, Some(crate::point::id(1, 0)));
            }
            _ => {
                crate::theme::button(r, t, s, CONTENT_X, y, "Connect", true, true, Some(crate::point::id(1, 0)));
            }
        }
        if !self.note.is_empty() {
            crate::theme::toast(r, t, s, &self.note);
        }
    }
}
