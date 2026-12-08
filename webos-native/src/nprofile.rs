//! The Nebula Profile beyond a sign-in code (the web player's profile pane, on the TV): sign in with an @handle and
//! a password, make a profile, recover one with its recovery key; signed in, rename it, change its colour, see and
//! remove its devices, link a TV by its code, change the password, delete the profile. Every field is typed on the
//! on-screen keyboard; every call goes to the account service in the background and the page says how it went.
use crate::account::{self, api};
use crate::keys::{Keyboard, Typed};
use crate::render::{Renderer, WHITE};
use crate::sheet::{Pick, Sheet};
use crate::text::{Text, MONO, REGULAR, SEMIBOLD};
use crate::theme::{self, INK2, INK3, LEFT};
use crate::ui::{px, Button, Nav, Screen, Services};
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Receiver};

/// The monogram colours the service accepts (cloud/profile.js AVATARS), as the web player offers them.
pub const COLOURS: [(&str, &str); 8] = [("Grey", "#636366"), ("Red", "#E50914"), ("Blue", "#0A84FF"), ("Green", "#30D158"), ("Purple", "#BF5AF2"), ("Orange", "#FF9F0A"), ("Pink", "#FF375F"), ("White", "#F2F2F7")];
const ROW_H: f32 = 76.0;
const ROW_Y: f32 = 190.0;
const ROW: u64 = 1;

#[derive(Clone, Copy, PartialEq)]
pub enum Form {
    SignIn,
    Create,
    Recover,
    Rename,
    Password,
    Delete,
    LinkTv,
}

impl Form {
    fn title(self) -> &'static str {
        match self {
            Form::SignIn => "Sign in with a password",
            Form::Create => "Make a Nebula Profile",
            Form::Recover => "Forgot your password",
            Form::Rename => "Your name",
            Form::Password => "Change the password",
            Form::Delete => "Delete the profile",
            Form::LinkTv => "Sign in another TV",
        }
    }

    /// Its fields: the label, whether it is secret (shown as dots), whether it takes words (a space bar).
    fn fields(self) -> &'static [(&'static str, bool, bool)] {
        match self {
            Form::SignIn => &[("@handle", false, false), ("Password", true, false)],
            Form::Create => &[("@handle (3 to 20: a to z, 0 to 9, _)", false, false), ("Your name", false, true), ("Password (8 or more)", true, false)],
            Form::Recover => &[("@handle", false, false), ("Recovery key", false, false), ("New password (8 or more)", true, false)],
            Form::Rename => &[("Name", false, true)],
            Form::Password => &[("Current password", true, false), ("New password (8 or more)", true, false)],
            Form::Delete => &[("Password", true, false)],
            Form::LinkTv => &[("The code that TV shows", false, false)],
        }
    }

    fn button(self) -> &'static str {
        match self {
            Form::SignIn => "Sign in",
            Form::Create => "Make the profile",
            Form::Recover => "Set the new password",
            Form::Rename => "Save",
            Form::Password => "Change it",
            Form::Delete => "Delete it for good",
            Form::LinkTv => "Sign that TV in",
        }
    }

    /// The words for what the service refused.
    fn why(self, status: u16, word: &str) -> String {
        match (self, status, word) {
            (_, 0, _) => "The account service could not be reached. Try again.".into(),
            (_, 429, _) => "Too many tries. Wait a minute and try again.".into(),
            (Form::SignIn, 401, _) => "Wrong @handle or password.".into(),
            (Form::Recover, 401, _) => "Wrong @handle or recovery key.".into(),
            (_, _, "bad handle") => "An @handle is 3 to 20 of a to z, 0 to 9 and _.".into(),
            (_, _, "bad password") => "A password is 8 characters or more.".into(),
            (_, _, "handle taken") => "That @handle is taken. Try another.".into(),
            (_, 403, _) => "Wrong password.".into(),
            (Form::LinkTv, 404, _) => "No TV shows that code (it lasts a few minutes). Check it and try again.".into(),
            _ => format!("That did not work ({status}{}{word}).", if word.is_empty() { "" } else { ": " }),
        }
    }
}

enum Mode {
    Menu,
    Form { form: Form, values: Vec<String>, at: usize, typing: Option<Keyboard> },
    Devices,
    /// A page that says how it went (and shows a recovery key once): OK goes on (a reload, after a sign-in or a deletion).
    Info { title: &'static str, words: String, key: Option<String>, then_reload: bool },
}

/// What a call to the service came back with.
pub(crate) enum Done {
    Me(Value),
    SignedIn { name: String, recovery: Option<String> },
    Saved(String),
    Removed,
    Failed(Form, u16, String),
    Gone,
}

pub struct NProfile {
    mode: Mode,
    at: usize,
    me: Option<Value>,
    rx: Option<Receiver<Done>>,
    note: (String, f32),
    busy: bool,
    sheet: Option<(Sheet, String)>,
    reload: bool,
}

fn device() -> Value {
    json!({ "name": "LG TV", "plat": "webos" })
}

/// One form's call to the account service (signing in, making or recovering a profile saves this TV's credentials).
pub(crate) fn run(agent: &ureq::Agent, form: Form, v: &[String]) -> Done {
    let agent = agent.clone();
    let handle = |s: &str| s.trim().trim_start_matches('@').to_lowercase();
    let signed = |answer: Result<Value, (u16, String)>| match answer {
        Ok(a) => match account::creds_of(&a) {
            Some(c) => {
                account::save_creds(&c);
                Done::SignedIn { name: c.name, recovery: a["recovery"].as_str().map(str::to_string) }
            }
            None => Done::Failed(form, 0, "no credentials".into()),
        },
        Err((st, w)) => Done::Failed(form, st, w),
    };
    match form {
        Form::SignIn => signed(api::post_open(&agent, "/v1/profile/signin", &json!({ "handle": handle(&v[0]), "password": v[1], "device": device() }))),
        Form::Create => signed(api::post_open(&agent, "/v1/profile", &json!({ "handle": handle(&v[0]), "name": v[1].trim(), "password": v[2], "device": device() }))),
        Form::Recover => signed(api::post_open(&agent, "/v1/profile/recover", &json!({ "handle": handle(&v[0]), "key": v[1].trim(), "password": v[2], "device": device() }))),
        Form::Rename => match api::send(&agent, "PUT", "/v1/profile", &json!({ "name": v[0].trim() })) {
            Ok(_) => Done::Saved("Your name is saved.".into()),
            Err((st, w)) => Done::Failed(form, st, w),
        },
        Form::Password => match api::send(&agent, "POST", "/v1/profile/password", &json!({ "current": v[0], "next": v[1], "device": device() })) {
            Ok(_) => Done::Saved("The password is changed. Your other devices are signed out.".into()),
            Err((st, w)) => Done::Failed(form, st, w),
        },
        Form::Delete => match api::send(&agent, "DELETE", "/v1/profile", &json!({ "password": v[0] })) {
            Ok(_) => Done::Gone,
            Err((st, w)) => Done::Failed(form, st, w),
        },
        Form::LinkTv => match api::send(&agent, "POST", "/v1/tv/approve", &json!({ "code": v[0].trim().to_uppercase() })) {
            Ok(_) => Done::Saved("That TV is signed in.".into()),
            Err((st, w)) => Done::Failed(form, st, w),
        },
    }
}

impl NProfile {
    /// Signed in: the profile's page. Not signed in: straight to `form` (sign in, make one, recover one).
    pub fn new(sv: &Services, form: Option<Form>) -> NProfile {
        let mut me = NProfile { mode: Mode::Menu, at: 0, me: None, rx: None, note: (String::new(), 0.0), busy: false, sheet: None, reload: false };
        match form {
            Some(f) => me.open_form(f),
            None => me.load(sv),
        }
        me
    }

    fn load(&mut self, sv: &Services) {
        let (tx, rx) = channel();
        let agent = sv.agent.clone();
        std::thread::spawn(move || {
            let _ = tx.send(api::get(&agent, "/v1/profile/me", true).map_or(Done::Failed(Form::Rename, 0, String::new()), Done::Me));
        });
        (self.rx, self.busy) = (Some(rx), true);
    }

    fn open_form(&mut self, form: Form) {
        let mut values = vec![String::new(); form.fields().len()];
        if form == Form::Rename {
            values[0] = self.me.as_ref().and_then(|m| m["name"].as_str()).unwrap_or("").to_string();
        }
        self.mode = Mode::Form { form, values, at: 0, typing: None };
    }

    /// The menu's rows, signed in: (words, what it is).
    fn menu(&self) -> Vec<(String, String, u8)> {
        let Some(me) = &self.me else { return Vec::new() };
        let name = me["name"].as_str().unwrap_or("");
        let colour = me["avatar"].as_str().and_then(|a| COLOURS.iter().find(|c| c.1.eq_ignore_ascii_case(a))).map_or("Grey", |c| c.0);
        let devices = me["devices"].as_array().map_or(0, |d| d.len());
        vec![
            ("Name".into(), name.to_string(), 1),
            ("Colour".into(), colour.to_string(), 2),
            ("Devices".into(), format!("{devices} signed in"), 3),
            ("Sign in another TV".into(), "Enter the code it shows".into(), 4),
            ("Change the password".into(), "Every other device is signed out".into(), 5),
            ("Delete the profile".into(), "Its history, list and settings go too".into(), 6),
        ]
    }

    fn submit(&mut self, sv: &Services) {
        let Mode::Form { form, values, .. } = &self.mode else { return };
        let (form, v) = (*form, values.clone());
        let (tx, rx) = channel();
        let agent = sv.agent.clone();
        std::thread::spawn(move || {
            let _ = tx.send(run(&agent, form, &v));
        });
        (self.rx, self.busy) = (Some(rx), true);
    }

    fn set_colour(&mut self, sv: &Services, hex: &str) {
        let (tx, rx) = channel();
        let (agent, hex) = (sv.agent.clone(), hex.to_string());
        std::thread::spawn(move || {
            let _ = tx.send(match api::send(&agent, "PUT", "/v1/profile", &json!({ "avatar": hex })) {
                Ok(_) => Done::Saved("The colour is saved.".into()),
                Err((st, w)) => Done::Failed(Form::Rename, st, w),
            });
        });
        (self.rx, self.busy) = (Some(rx), true);
    }

    fn remove_device(&mut self, sv: &Services, id: &str) {
        let (tx, rx) = channel();
        let (agent, path) = (sv.agent.clone(), format!("/v1/profile/device/{id}"));
        std::thread::spawn(move || {
            let _ = tx.send(match api::send(&agent, "DELETE", &path, &Value::Null) {
                Ok(_) => Done::Removed,
                Err((st, w)) => Done::Failed(Form::Rename, st, w),
            });
        });
        (self.rx, self.busy) = (Some(rx), true);
    }

    fn devices(&self) -> Vec<Value> {
        self.me.as_ref().and_then(|m| m["devices"].as_array().cloned()).unwrap_or_default()
    }

    fn form_key(&mut self, b: Button, sv: &Services) -> Nav {
        let Mode::Form { form, values, at, typing } = &mut self.mode else { return Nav::Stay };
        let n = form.fields().len();
        if let Some(keys) = typing {
            match keys.key(b) {
                Typed::Stay => values[*at] = keys.text.clone(),
                Typed::Leave => *typing = None,
                Typed::Done => {
                    values[*at] = keys.text.clone();
                    *typing = None;
                    *at = (*at + 1).min(n);
                }
            }
            return Nav::Stay;
        }
        match b {
            Button::Back | Button::Exit => {
                if self.me.is_some() {
                    self.mode = Mode::Menu;
                    return Nav::Stay;
                }
                return Nav::Pop;
            }
            Button::Up if *at > 0 => *at -= 1,
            Button::Down if *at < n => *at += 1,
            Button::Ok if *at < n => {
                let words = form.fields()[*at].2;
                let mut keys = if words { Keyboard::for_words() } else { Keyboard::default() };
                keys.text = values[*at].clone();
                *typing = Some(keys);
            }
            Button::Ok if !self.busy => self.submit(sv),
            _ => {}
        }
        Nav::Stay
    }
}

impl Screen for NProfile {
    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        if let Some((sheet, what)) = &mut self.sheet {
            let what = what.clone();
            match sheet.key(b) {
                Pick::Stay => {}
                Pick::Closed => self.sheet = None,
                Pick::Chose(i) => {
                    self.sheet = None;
                    if what == "colour" {
                        self.set_colour(sv, COLOURS[i as usize].1);
                    } else {
                        self.remove_device(sv, &what);
                    }
                }
            }
            return Nav::Stay;
        }
        match &mut self.mode {
            Mode::Form { .. } => return self.form_key(b, sv),
            Mode::Info { then_reload, .. } => {
                if matches!(b, Button::Ok | Button::Back | Button::Exit) {
                    if *then_reload {
                        return Nav::Reload;
                    }
                    self.mode = Mode::Menu;
                }
                return Nav::Stay;
            }
            Mode::Devices => {
                let list = self.devices();
                match b {
                    Button::Back | Button::Exit => (self.mode, self.at) = (Mode::Menu, 2),
                    Button::Up if self.at > 0 => self.at -= 1,
                    Button::Down if self.at + 1 < list.len() => self.at += 1,
                    Button::Ok => {
                        if let Some(d) = list.get(self.at).filter(|d| d["me"] != true) {
                            let id = d["id"].as_str().unwrap_or("").to_string();
                            let name = d["name"].as_str().unwrap_or("this device");
                            self.sheet = Some((Sheet::new(&format!("Sign {name} out?"), "It keeps nothing of the profile after that.", vec![("Sign it out".into(), 0, true)]), id));
                        }
                    }
                    _ => {}
                }
                return Nav::Stay;
            }
            Mode::Menu => {}
        }
        let rows = self.menu();
        match b {
            Button::Back | Button::Exit => return if self.reload { Nav::Reload } else { Nav::Pop },
            Button::Left => return Nav::Rail,
            Button::Up if self.at > 0 => self.at -= 1,
            Button::Down if self.at + 1 < rows.len() => self.at += 1,
            Button::Ok => match rows.get(self.at).map(|r| r.2) {
                Some(1) => self.open_form(Form::Rename),
                Some(2) => {
                    let items = COLOURS.iter().enumerate().map(|(i, c)| (c.0.to_string(), i as u8, false)).collect();
                    self.sheet = Some((Sheet::new("Colour", "Your monogram's colour on every device.", items), "colour".into()));
                }
                Some(3) => (self.mode, self.at) = (Mode::Devices, 0),
                Some(4) => self.open_form(Form::LinkTv),
                Some(5) => self.open_form(Form::Password),
                Some(6) => self.open_form(Form::Delete),
                _ => {}
            },
            _ => {}
        }
        Nav::Stay
    }

    fn update(&mut self, _dt: f32, sv: &Services) -> bool {
        self.busy || sv.now < self.note.1
    }

    fn pump(&mut self, _r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        let Some(done) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) else { return false };
        (self.rx, self.busy) = (None, false);
        match done {
            Done::Me(me) => self.me = Some(me),
            Done::SignedIn { name, recovery } => {
                let hello = format!("This TV is signed in as {}. OK to go on.", if name.is_empty() { "your profile" } else { &name });
                self.mode = match recovery {
                    Some(key) => Mode::Info { title: "Your recovery key", words: "Write it down now: it is the only way back in if you forget the password, and it is shown once. It works one time; using it gives you a new one.".into(), key: Some(key), then_reload: true },
                    None => Mode::Info { title: "Signed in", words: hello, key: None, then_reload: true },
                };
            }
            Done::Saved(words) => {
                self.note = (words, sv.now + 5.0);
                self.mode = Mode::Menu;
                self.reload = true;
                self.load(sv);
            }
            Done::Removed => {
                self.note = ("That device is signed out.".into(), sv.now + 5.0);
                self.load(sv);
            }
            Done::Gone => {
                account::forget();
                self.note = ("The profile is deleted.".into(), sv.now + 5.0);
                self.mode = Mode::Info { title: "Deleted", words: "The profile and everything it kept are gone. This TV goes on without one. OK to go on.".into(), key: None, then_reload: true };
            }
            Done::Failed(form, status, word) => self.note = (form.why(status, &word), sv.now + 6.0),
        }
        true
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        let handle = self.me.as_ref().and_then(|m| m["handle"].as_str()).map(|h| format!("@{h}")).unwrap_or_default();
        match &self.mode {
            Mode::Menu => {
                theme::header(r, t, s, "Nebula Profile", if handle.is_empty() { "Nebula Profile" } else { &handle });
                if self.me.is_none() {
                    t.draw(r, REGULAR, px(theme::BODY, s), LEFT * s, (ROW_Y + 30.0) * s, if self.busy { "Loading your profile\u{2026}" } else { "Your profile could not be read. Back, then try again." }, INK2);
                }
                for (i, (name, value, _)) in self.menu().iter().enumerate() {
                    let y = ROW_Y + i as f32 * (ROW_H + 12.0);
                    let (ink, ink2) = theme::row(r, s, LEFT, y, 1100.0, ROW_H, i == self.at);
                    let ink = if name == "Delete the profile" { [255, 105, 97, 255] } else { ink };
                    t.draw(r, SEMIBOLD, px(theme::BODY, s), (LEFT + 28.0) * s, (y + ROW_H / 2.0 + 7.0) * s, name, ink);
                    let w = t.width(REGULAR, px(theme::SMALL, s), value) / s;
                    t.draw(r, REGULAR, px(theme::SMALL, s), (LEFT + 1100.0 - 28.0 - w) * s, (y + ROW_H / 2.0 + 6.0) * s, value, ink2);
                    crate::point::spot(LEFT * s, y * s, 1100.0 * s, ROW_H * s, crate::point::id(ROW, i as u64));
                }
            }
            Mode::Devices => {
                theme::header(r, t, s, "Nebula Profile", "Devices");
                t.draw(r, REGULAR, px(theme::SMALL, s), LEFT * s, 150.0 * s, "OK on one signs it out.", INK3);
                for (i, d) in self.devices().iter().enumerate().take(9) {
                    let y = ROW_Y + i as f32 * (ROW_H + 12.0);
                    let (ink, ink2) = theme::row(r, s, LEFT, y, 1100.0, ROW_H, i == self.at);
                    let name = format!("{}{}", d["name"].as_str().unwrap_or("Device"), if d["me"] == true { " (this TV)" } else { "" });
                    t.draw(r, SEMIBOLD, px(theme::BODY, s), (LEFT + 28.0) * s, (y + ROW_H / 2.0 + 7.0) * s, &name, ink);
                    let plat = d["plat"].as_str().unwrap_or("");
                    let w = t.width(REGULAR, px(theme::SMALL, s), plat) / s;
                    t.draw(r, REGULAR, px(theme::SMALL, s), (LEFT + 1100.0 - 28.0 - w) * s, (y + ROW_H / 2.0 + 6.0) * s, plat, ink2);
                    crate::point::spot(LEFT * s, y * s, 1100.0 * s, ROW_H * s, crate::point::id(ROW, i as u64));
                }
            }
            Mode::Info { title, words, key, .. } => {
                theme::header(r, t, s, "Nebula Profile", title);
                theme::para(r, t, s, LEFT, 160.0, 1100.0, words, INK2, 4);
                if let Some(key) = key {
                    t.draw(r, MONO, px(44.0, s), LEFT * s, 330.0 * s, key, WHITE);
                    theme::draw_facts(r, t, s, LEFT, 420.0, "OK: I HAVE WRITTEN IT DOWN", INK3);
                }
            }
            Mode::Form { form, values, at, typing } => {
                theme::header(r, t, s, "Nebula Profile", form.title());
                let fields = form.fields();
                for (i, (label, secret, _)) in fields.iter().enumerate() {
                    let y = ROW_Y + i as f32 * (ROW_H + 30.0);
                    t.draw(r, REGULAR, px(theme::SMALL, s), LEFT * s, (y - 8.0) * s, label, INK3);
                    let (ink, _) = theme::row(r, s, LEFT, y, 900.0, ROW_H - 10.0, i == *at && typing.is_none());
                    let shown = if *secret { "\u{2022}".repeat(values[i].chars().count()) } else { values[i].clone() };
                    t.draw(r, REGULAR, px(theme::BODY, s), (LEFT + 24.0) * s, (y + 42.0) * s, &shown, ink);
                    crate::point::spot(LEFT * s, y * s, 900.0 * s, (ROW_H - 10.0) * s, crate::point::id(ROW, i as u64));
                }
                let by = ROW_Y + fields.len() as f32 * (ROW_H + 30.0) + 10.0;
                theme::button(r, t, s, LEFT, by, if self.busy { "Working\u{2026}" } else { form.button() }, true, *at == fields.len() && typing.is_none(), Some(crate::point::id(ROW, fields.len() as u64)));
                if *form == Form::SignIn {
                    t.draw(r, REGULAR, px(theme::SMALL, s), LEFT * s, (by + 100.0) * s, "No profile yet? Back, then Make a Nebula Profile. Forgot the password? Back, then Forgot your password.", INK3);
                }
                if let Some(keys) = typing {
                    r.rrect(1000.0 * s, 160.0 * s, 900.0 * s, 620.0 * s, theme::R_PANEL * s, [20, 20, 24, 245]);
                    keys.draw(r, t, s, 1030.0, 190.0);
                }
            }
        }
        if let Some((sheet, _)) = &self.sheet {
            sheet.draw(r, t, s);
        }
        if sv.now < self.note.1 {
            theme::toast(r, t, s, &self.note.0);
        }
    }

    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Inherit
    }

    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        if let Some((sheet, _)) = &mut self.sheet {
            return crate::point::zone(id) == crate::sheet::ZONE && sheet.point(crate::point::n(id));
        }
        if let Mode::Form { typing: Some(keys), .. } = &mut self.mode {
            return Keyboard::owns(id) && keys.point(id);
        }
        if crate::point::zone(id) != ROW {
            return false;
        }
        let n = crate::point::n(id) as usize;
        let slot = match &mut self.mode {
            Mode::Form { at, .. } => at,
            _ => &mut self.at,
        };
        let changed = *slot != n;
        *slot = n;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against a local cloud (`NEBULA_CLOUD=http://127.0.0.1:3342 NEBULA_DATA=<empty folder> cargo test -- --ignored
    /// live_profile`): make a profile, rename it, sign another TV in by its code, change the password, sign in with
    /// the new one, recover with the key, delete the profile.
    #[test]
    #[ignore]
    fn live_profile_from_making_to_deleting() {
        let agent = ureq::Agent::new_with_defaults();
        let v = |xs: &[&str]| xs.iter().map(|x| x.to_string()).collect::<Vec<String>>();
        let handle = format!("tv{}", crate::progress::now_ms() as u64 % 1_000_000);
        let key = match run(&agent, Form::Create, &v(&[&format!("@{handle}"), "Test TV", "password1"])) {
            Done::SignedIn { recovery: Some(k), .. } => k,
            _ => panic!("made"),
        };
        assert!(account::load_creds().is_some(), "this TV holds the profile's credentials");
        assert!(matches!(run(&agent, Form::Create, &v(&[&handle, "Again", "password1"])), Done::Failed(_, 409, ref w) if w == "handle taken"));
        assert!(matches!(run(&agent, Form::Rename, &v(&["Living room"])), Done::Saved(_)));
        let me = api::get(&agent, "/v1/profile/me", true).unwrap();
        assert_eq!((me["handle"].as_str(), me["name"].as_str()), (Some(handle.as_str()), Some("Living room")));
        // another TV shows a code; this one approves it
        let code = account::tv_code(&agent).unwrap();
        assert!(matches!(run(&agent, Form::LinkTv, &v(&[&code.code.to_lowercase()])), Done::Saved(_)));
        assert!(matches!(account::tv_poll(&agent, &code.poll), account::Poll::Linked(_)));
        assert!(matches!(run(&agent, Form::Password, &v(&["wrong-one", "password2"])), Done::Failed(_, 403, _)));
        assert!(matches!(run(&agent, Form::Password, &v(&["password1", "password2"])), Done::Saved(_)));
        assert!(matches!(run(&agent, Form::SignIn, &v(&[&handle, "password1"])), Done::Failed(_, 401, _)));
        assert!(matches!(run(&agent, Form::SignIn, &v(&[&handle.to_uppercase(), "password2"])), Done::SignedIn { recovery: None, .. }));
        assert!(matches!(run(&agent, Form::Recover, &v(&[&handle, &key, "password3"])), Done::SignedIn { recovery: Some(_), .. }));
        assert!(matches!(run(&agent, Form::Delete, &v(&["password2"])), Done::Failed(_, 403, _)));
        assert!(matches!(run(&agent, Form::Delete, &v(&["password3"])), Done::Gone));
        assert!(matches!(run(&agent, Form::SignIn, &v(&[&handle, "password3"])), Done::Failed(_, 401, _)));
    }
}
