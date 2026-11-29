//! The Add-ons page: the viewer's list (order, on or off, remove), adding one
//! from a phone or by typing its address, and playing an address directly.
mod configure;
mod look;
mod pointer;

use crate::account::{self, SITE};
use crate::addon;
use crate::addonlist::{self, Entry};
use crate::keys::{Keyboard, Typed};
use crate::pics::Pics;
use crate::play::Play;
use crate::player::PlayerScreen;
use crate::render::Renderer;
use crate::signin::qr_modules;
use crate::text::Text;
use crate::ui::{Button, Nav, Screen, Services};
use serde_json::Value;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

const TOP: [&str; 3] = ["Add via phone", "Type an address", "Play an address"];
const ROW_Y: f32 = 330.0;
const ROW_H: f32 = 96.0;
const ROW_GAP: f32 = 8.0;
/// A phone has this long to send an add-on after the code is shown.
const PAIR_SECS: f32 = 180.0;
/// Choosing settings takes longer than pasting a link.
const PAIR_SECS_CFG: f32 = 600.0;

/// Text made safe to ride in an address.
fn escape(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

enum Mode {
    List,
    /// Waiting for a phone: the code's modules, the topic it listens on, when it gives up; for Configure,
    /// the add-on whose settings change (its address and name).
    Pair { qr: Option<(usize, Vec<bool>)>, until: f32, stop: Sender<()>, cfg: Option<(String, String)> },
    /// Configure brought another add-on, or one from another site: the viewer says whether it takes the place.
    Confirm { old: String, new: String, name: String, logo: String, was: String },
    /// Typing an address: to add (`play` false) or to play.
    Type { keys: Keyboard, play: bool },
}

pub struct Addons {
    entries: Vec<Entry>,
    /// The list after a load or a change, or why it failed.
    rx: Receiver<Result<Value, String>>,
    tx: Sender<Result<Value, String>>,
    busy: bool,
    note: (String, f32),
    /// 0 = the buttons on top, then one per add-on.
    row: usize,
    col: usize,
    /// Remove was pressed once on this add-on; again within the time removes it.
    armed: Option<(String, f32)>,
    changed: bool,
    /// The list has arrived once: every answer after that is a change.
    loaded: bool,
    mode: Mode,
    logos: Pics,
    scroll: f32,
    /// How fast `scroll` is moving (its spring).
    glide: f32,
    signed_in: Option<String>,
    /// The add-ons whose manifest says they have settings.
    configurable: Vec<String>,
    cfg_rx: Receiver<String>,
    cfg_tx: Sender<String>,
    /// A Configure swap is on its way: the add-on's name, for saying it is done.
    swapping: Option<String>,
    /// The pointer gave the focus to a row: the list stays where it is.
    held: bool,
}

impl Addons {
    pub fn new(sv: &Services) -> Addons {
        let (tx, rx) = channel();
        let (cfg_tx, cfg_rx) = channel();
        let me = Addons { entries: Vec::new(), rx, tx, busy: true, note: (String::new(), 0.0), row: 0, col: 0, armed: None, changed: false, loaded: false, mode: Mode::List, logos: Pics::new(&sv.loader), scroll: 0.0, glide: 0.0, signed_in: account::load_creds().map(|c| c.name), configurable: Vec::new(), cfg_rx, cfg_tx, swapping: None, held: false };
        let (agent, tx) = (sv.agent.clone(), me.tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(addonlist::load(&agent));
        });
        me
    }

    /// Runs a change to the list in the background; the new list comes back on the channel.
    fn change(&mut self, sv: &Services, change: impl FnOnce(&mut Value) + Send + 'static) {
        self.busy = true;
        let (agent, tx) = (sv.agent.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(addonlist::change(&agent, change));
        });
    }

    /// Looks an address up and adds it: its manifest must answer and name itself.
    fn add(&mut self, sv: &Services, typed: &str) {
        let Some(url) = addonlist::manifest_url(typed) else {
            self.note = ("That is not an add-on's address.".to_string(), sv.now + 6.0);
            return;
        };
        self.busy = true;
        let (agent, tx) = (sv.agent.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let answer = match addon::get_json(&agent, &url) {
                Some(m) if m["name"].is_string() || m["id"].is_string() => {
                    let (name, logo) = (m["name"].as_str().unwrap_or("Add-on").to_string(), m["logo"].as_str().unwrap_or("").to_string());
                    addonlist::change(&agent, move |doc| addonlist::add(doc, &url, &name, &logo, addonlist::now_ms()))
                }
                _ => Err("No add-on answered at that address.".to_string()),
            };
            let _ = tx.send(answer);
        });
    }

    /// The code a phone scans. `cfg`: Configure's add-on (its address, name and settings page), whose page
    /// rides along so the phone can open it.
    fn start_pair(&mut self, sv: &Services, cfg: Option<(String, String, String)>) {
        let topic = format!("nuvio{}", addonlist::random(16, b"0123456789abcdef"));
        let key = addonlist::random(24, b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789");
        let (stop, stopped) = channel::<()>();
        let (agent, tx) = (sv.agent.clone(), self.tx.clone());
        let link = format!("{SITE}/pair.html#t={topic}&k={key}");
        let qr = match &cfg {
            // An address too long for one code leaves the page out.
            Some((_, name, page)) => qr_modules(&format!("{link}&c={}&n={}", escape(page), escape(name))).or_else(|| qr_modules(&format!("{link}&n={}", escape(name)))),
            None => qr_modules(&link),
        };
        let (mark, secs) = if cfg.is_some() { ('\u{2}', PAIR_SECS_CFG) } else { ('\u{1}', PAIR_SECS) };
        std::thread::spawn(move || {
            // The pairing page posts the scrambled address to this topic; it is read every few seconds until it comes.
            let url = format!("https://ntfy.sh/{topic}/json?poll=1");
            for _ in 0..(secs / 2.5) as usize {
                if stopped.recv_timeout(Duration::from_millis(2500)) != Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                    return;
                }
                let Some(body) = crate::images::fetch(&agent, &url) else { continue };
                for line in String::from_utf8_lossy(&body).lines() {
                    let msg: Value = serde_json::from_str(line).unwrap_or(Value::Null);
                    let found = msg["message"].as_str().filter(|_| msg["event"] == "message").and_then(|m| addonlist::unscramble(m, &key)).filter(|u| u.contains("manifest.json"));
                    if let Some(sent) = found {
                        let _ = tx.send(Err(format!("{mark}{sent}")));
                        return;
                    }
                }
            }
        });
        self.mode = Mode::Pair { qr, until: sv.now + secs, stop, cfg: cfg.map(|(url, name, _)| (url, name)) };
    }

    fn leave(&self) -> Nav {
        if self.changed {
            Nav::Reload
        } else {
            Nav::Pop
        }
    }

    fn list_key(&mut self, b: Button, sv: &Services) -> Nav {
        let cols = match self.entries.get(self.row.wrapping_sub(1)) {
            _ if self.row == 0 => TOP.len() + 1,
            Some(e) if self.configurable.contains(&e.url) => 5,
            _ => 4,
        };
        match b {
            Button::Back | Button::Exit => return self.leave(),
            Button::Up if self.row > 0 => (self.row, self.col) = (self.row - 1, if self.row == 1 { 0 } else { self.col }),
            Button::Down if self.row < self.entries.len() => (self.row, self.col) = (self.row + 1, if self.row == 0 { 2 } else { self.col }),
            Button::Left if self.col > 0 => self.col -= 1,
            Button::Right if self.col + 1 < cols => self.col += 1,
            Button::Ok if self.busy => {}
            Button::Ok if self.row == 0 => match self.col {
                0 => self.start_pair(sv, None),
                1 | 2 => self.mode = Mode::Type { keys: Keyboard::default(), play: self.col == 2 },
                _ if self.signed_in.is_some() && sv.profiles.lock().is_ok_and(|p| p.len() > 1) => return Nav::Push(Box::new(crate::who::Who::new(sv))),
                _ if self.signed_in.is_some() => {}
                _ => return Nav::Push(Box::new(crate::signin::SignIn::new(sv))),
            },
            Button::Ok => {
                let Some(e) = self.entries.get(self.row - 1).cloned() else { return Nav::Stay };
                let at = addonlist::now_ms();
                match self.col {
                    0 | 1 => {
                        let by = if self.col == 0 { -1 } else { 1 };
                        let to = self.row as i32 + by;
                        if to >= 1 && to as usize <= self.entries.len() {
                            self.row = to as usize;
                            self.change(sv, move |doc| addonlist::shift(doc, &e.url, by, at));
                        }
                    }
                    2 => {
                        account::set_addon_off(&e.url, !e.off);
                        self.entries[self.row - 1].off = !e.off;
                        self.changed = true;
                    }
                    4 => self.configure(&e, sv),
                    _ if self.armed.as_ref().is_some_and(|(url, until)| *url == e.url && sv.now < *until) => {
                        self.armed = None;
                        self.row = self.row.min(self.entries.len() - 1).max(1);
                        self.change(sv, move |doc| addonlist::remove(doc, &e.url, at));
                    }
                    _ => self.armed = Some((e.url, sv.now + 4.0)),
                }
            }
            _ => {}
        }
        Nav::Stay
    }
}

impl Screen for Addons {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Here(crate::rail::Entry::Addons)
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        self.held = false;
        match &mut self.mode {
            Mode::List => return self.list_key(b, sv),
            Mode::Pair { stop, .. } => {
                if matches!(b, Button::Back | Button::Exit) {
                    let _ = stop.send(());
                    self.mode = Mode::List;
                }
            }
            Mode::Confirm { old, new, name, logo, .. } => match b {
                Button::Ok => {
                    let (old, new, name, logo) = (old.clone(), new.clone(), name.clone(), logo.clone());
                    self.swapping = Some(name.clone());
                    self.confirm_replace(sv, old, new, name, logo);
                }
                Button::Back | Button::Exit => self.mode = Mode::List,
                _ => {}
            },
            Mode::Type { keys, play } => match keys.key(b) {
                Typed::Stay => {}
                Typed::Leave => self.mode = Mode::List,
                Typed::Done => {
                    let (text, play) = (keys.text.trim().to_string(), *play);
                    self.mode = Mode::List;
                    if play && (text.starts_with("http://") || text.starts_with("https://")) {
                        return Nav::Push(Box::new(PlayerScreen::new(Play::bare("Custom URL", &text), sv)));
                    } else if play {
                        self.note = ("An address to play starts with http:// or https://".to_string(), sv.now + 6.0);
                    } else {
                        self.add(sv, &text);
                    }
                }
            },
        }
        Nav::Stay
    }

    fn update(&mut self, dt: f32, sv: &Services) -> bool {
        if let Mode::Pair { until, .. } = &self.mode {
            if sv.now > *until {
                (self.mode, self.note) = (Mode::List, ("No phone sent an add-on. Try again.".to_string(), sv.now + 6.0));
            }
        }
        let target = if self.held { self.scroll } else if self.row == 0 { 0.0 } else { ((self.row as f32 - 2.0) * (ROW_H + ROW_GAP)).max(0.0) };
        crate::ui::spring(&mut self.scroll, &mut self.glide, target, crate::ui::GLIDE, dt) | self.busy | (sv.now < self.note.1) | self.armed.as_ref().is_some_and(|(_, until)| sv.now < *until) | matches!(self.mode, Mode::Pair { .. }) | self.logos.busy(sv.now)
    }

    fn pump(&mut self, r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        let mut changed = self.logos.pump(r, sv.now, sv.frame);
        while let Ok(url) = self.cfg_rx.try_recv() {
            if !self.configurable.contains(&url) {
                self.configurable.push(url);
                changed = true;
            }
        }
        while let Ok(answer) = self.rx.try_recv() {
            changed = true;
            match answer {
                Ok(doc) => {
                    self.entries = addonlist::entries(&doc, &account::addons_off());
                    configure::look(&sv.agent, &self.entries, self.cfg_tx.clone());
                    if let Some(name) = self.swapping.take() {
                        self.note = (format!("{name} uses its new settings."), sv.now + 6.0);
                    }
                    self.changed |= self.loaded;
                    self.loaded = true;
                    (self.busy, self.row) = (false, self.row.min(self.entries.len()));
                    for (i, e) in self.entries.iter().enumerate().filter(|(_, e)| e.logo.starts_with("http")) {
                        self.logos.want(i as u64, &e.logo, (64.0 * sv.s) as u32, (64.0 * sv.s) as u32);
                    }
                }
                // Configure: the phone sent the add-on's new address.
                Err(sent) if sent.starts_with('\u{2}') => {
                    let cfg = match std::mem::replace(&mut self.mode, Mode::List) {
                        Mode::Pair { cfg, .. } => cfg,
                        _ => None,
                    };
                    if let Some((old, name)) = cfg {
                        self.swapping = Some(name.clone());
                        self.configured(sv, &old, &name, &sent[1..]);
                    }
                }
                // Configure brought another add-on: the viewer is asked.
                Err(sent) if sent.starts_with('\u{3}') => {
                    let parts: Vec<String> = sent[1..].split('\u{0}').map(str::to_string).collect();
                    if let [old, new, name, logo] = &parts[..] {
                        let was = self.entries.iter().find(|e| e.url == *old).map_or("this add-on".to_string(), |e| e.name.clone());
                        (self.busy, self.note.1, self.swapping) = (false, 0.0, None);
                        self.mode = Mode::Confirm { old: old.clone(), new: new.clone(), name: name.clone(), logo: logo.clone(), was };
                    }
                }
                // A phone sent an address: it is added like a typed one.
                Err(sent) if sent.starts_with('\u{1}') => {
                    self.mode = Mode::List;
                    self.add(sv, &sent[1..]);
                }
                Err(why) => (self.busy, self.note, self.swapping) = (false, (why, sv.now + 7.0), None),
            }
        }
        changed
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        self.paint(r, t, sv);
    }

    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        self.point_at(id)
    }

    fn click(&mut self, id: Option<u64>, sv: &Services) -> Nav {
        self.click_at(id, sv)
    }

    fn close(&mut self, r: &mut Renderer) {
        if let Mode::Pair { stop, .. } = &self.mode {
            let _ = stop.send(());
        }
        self.logos.close(r);
    }
}
