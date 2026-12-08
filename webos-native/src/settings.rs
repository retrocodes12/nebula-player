//! Settings, the og's TV console (`#setConsole`): a rounded panel with the groups
//! down its left (YOU, LOOK, WATCH, SYSTEM, SHOW ONLY, each entry an icon and a
//! name), and the chosen group's title, what it is about and its rows on the right,
//! the rows that stay on this TV marked so. What is chosen here is the profile's
//! own setting everywhere (the account keeps it); looks of subtitles and a few
//! choices about this TV stay on the TV.
use crate::account;
use crate::addons::Addons;
use crate::prefs;
use crate::render::{Renderer, WHITE};
use crate::signin::SignIn;
use crate::subs::{self, Style};
use crate::text::{Text, MEDIUM, MONO_WIDE, REGULAR, SEMIBOLD};
use crate::theme::{self, INK, INK2, INK3};
use crate::ui::{px, Button, Nav, Screen, Services};
use crate::who::Who;
use serde_json::{json, Value};

/// The menu: the group label over an entry (empty = none), its name, what the group is about, its icon.
const GROUPS: [(&str, &str, &str, &crate::vicon::Icon); 9] = [
    ("You", "Profile", "Sign in once and your add-ons, progress and My List follow you to every device.", &crate::vicon::PROFILE),
    ("", "Party", "Watch in sync with friends using a code.", &crate::vicon::PARTY_SET),
    ("Look", "Home", "Featured, Continue Watching and the rows of Home.", &crate::vicon::HOME),
    ("Watch", "Playback", "The player, the next episode, languages and subtitles.", &crate::vicon::PLAYBACK),
    ("", "Streams", "How a title's streams are listed, and whether the player picks one for you.", &crate::vicon::STREAMS_SET),
    ("", "Add-ons", "Add, rank and manage your add-ons.", &crate::vicon::ADDONS),
    ("System", "About", "Version and this TV.", &crate::vicon::ABOUT),
    ("Show only", "This device", "The settings that stay on this device.", &crate::vicon::DEVICE),
    ("", "Synced", "The settings that follow your profile.", &crate::vicon::SYNCED),
];
/// The console's pane: its left edge, width, and where its rows start.
const PANE_X: f32 = 575.0;
const PANE_W: f32 = 1262.0;
const ROWS_Y: f32 = 169.0;
const PITCH: f32 = 85.0;

type Choices = &'static [(&'static str, &'static str)];

enum Kind {
    /// One of a few values of a synced setting: its key, the choices, which is the default.
    Choice(&'static str, Choices, usize),
    /// A synced on/off setting and what it is when never set.
    Toggle(&'static str, bool),
    /// The same, read as Show and Hide.
    Shown(&'static str, bool),
    Lang(&'static str),
    /// One of the subtitle looks (its place in the panel's order).
    Look(usize),
    SignIn,
    /// The Nebula Profile page, or one of its forms when signed out.
    Profile(Option<crate::nprofile::Form>),
    SignOut,
    Switch,
    AskWho,
    Buffer,
    Addons,
    Support,
    Manage,
    /// A tracking service's page.
    Track(&'static str),
    Party,
    Info,
}

struct Row {
    name: &'static str,
    sub: String,
    value: String,
    kind: Kind,
}

impl Row {
    /// The setting stays on this TV (marked "This device"); Some(false) = it follows the profile; None = not a setting.
    fn device(&self) -> Option<bool> {
        match self.kind {
            Kind::AskWho | Kind::Buffer | Kind::Look(_) => Some(true),
            Kind::Choice(..) | Kind::Toggle(..) | Kind::Shown(..) | Kind::Lang(_) => Some(false),
            _ => None,
        }
    }
}

pub struct Settings {
    group: usize,
    /// The focused row of the pane; None while the focus is on the groups.
    row: Option<usize>,
    scroll: f32,
    /// How fast `scroll` is moving (its spring).
    glide: f32,
    /// A language is being chosen for this setting: the highlighted entry.
    choosing: Option<(&'static str, usize)>,
    /// Sign out was pressed once; again within the time signs out.
    armed_until: f32,
    account: Option<String>,
    looked: f32,
    /// The pointer gave the focus to a row: the pane stays where it is (it would slide under the pointer).
    held: bool,
}

impl Settings {
    pub fn new(_sv: &Services) -> Settings {
        Settings { group: 0, row: None, scroll: 0.0, glide: 0.0, choosing: None, armed_until: 0.0, account: account::load_creds().map(|c| c.name), looked: 0.0, held: false }
    }

    fn rows(&self, sv: &Services) -> Vec<Row> {
        match self.group {
            7 | 8 => (0..7).flat_map(|g| self.rows_of(g, sv)).filter(|r| r.device() == Some(self.group == 7)).collect(),
            g => self.rows_of(g, sv),
        }
    }

    fn rows_of(&self, group: usize, sv: &Services) -> Vec<Row> {
        let p = &sv.prefs;
        let choice = |name: &'static str, sub: &str, key: &'static str, list: Choices, default: usize| {
            let now = prefs::text(p, key);
            let at = list.iter().position(|(v, _)| *v == now).unwrap_or(default);
            Row { name, sub: sub.to_string(), value: list[at].1.to_string(), kind: Kind::Choice(key, list, default) }
        };
        let toggle = |name: &'static str, sub: &str, key: &'static str, default: bool| {
            let on = prefs::get(p, key).as_bool().unwrap_or(default);
            Row { name, sub: sub.to_string(), value: if on { "On" } else { "Off" }.to_string(), kind: Kind::Toggle(key, default) }
        };
        let shown = |name: &'static str, sub: &str, key: &'static str, default: bool| {
            let on = prefs::get(p, key).as_bool().unwrap_or(default);
            Row { name, sub: sub.to_string(), value: if on { "Show" } else { "Hide" }.to_string(), kind: Kind::Shown(key, default) }
        };
        let shown_toggle = |name: &'static str, sub: &str, key: &'static str| toggle(name, sub, key, true);
        let lang = |name: &'static str, sub: &str, key: &'static str| {
            let code = prefs::text(p, key);
            Row { name, sub: sub.to_string(), value: if code.is_empty() { "English (not chosen)".to_string() } else { prefs::lang_name(&code).to_string() }, kind: Kind::Lang(key) }
        };
        let plain = |name: &'static str, sub: String, value: &str, kind: Kind| Row { name, sub, value: value.to_string(), kind };
        match group {
            0 => {
                let mut rows = Vec::new();
                match &self.account {
                    Some(name) => {
                        let armed = sv.now < self.armed_until;
                        rows.push(plain("Signed in", format!("As {}. Your add-ons, progress and My List are in step with your other devices.", if name.is_empty() { "your profile" } else { name }), if armed { "Press again to sign out" } else { "Sign out of this TV" }, Kind::SignOut));
                        rows.push(plain("Nebula Profile", "Your name and colour, your devices, signing in another TV, the password.".to_string(), "Open", Kind::Profile(None)));
                        rows.push(plain("Manage profiles", "Add one, rename, change a colour, or remove one. Up to six.".to_string(), "Open", Kind::Manage));
                        if sv.profiles.lock().is_ok_and(|l| l.len() > 1) {
                            let who = sv.profiles.lock().ok().and_then(|l| l.iter().find(|x| x.id == account::viewer().0).map(|x| x.name.clone())).unwrap_or_default();
                            rows.push(plain("Who's watching", format!("Now: {who}. Each profile has its own history, list and settings."), "Switch", Kind::Switch));
                            rows.push(plain("Ask at launch", "Ask who's watching every time the app opens.".to_string(), if account::device("who_ask") == "0" { "Off" } else { "On" }, Kind::AskWho));
                        }
                    }
                    None => {
                        rows.push(plain("Sign in or create a profile", "Sync add-ons, progress and My List across your devices. A code to approve from your phone.".to_string(), "Sign in", Kind::SignIn));
                        rows.push(plain("Sign in with a password", "Your @handle and password, typed here.".to_string(), "Sign in", Kind::Profile(Some(crate::nprofile::Form::SignIn))));
                        rows.push(plain("Make a Nebula Profile", "An @handle and a password, no email.".to_string(), "Make one", Kind::Profile(Some(crate::nprofile::Form::Create))));
                        rows.push(plain("Forgot your password", "Set a new one with your recovery key.".to_string(), "Open", Kind::Profile(Some(crate::nprofile::Form::Recover))));
                    }
                }
                rows
            }
            3 => vec![
                choice("Seek step", "How far left and right jump.", "seekStep", &[("5", "5 s"), ("10", "10 s"), ("15", "15 s"), ("30", "30 s")], 1),
                toggle("Next episode by itself", "The next episode starts after a countdown.", "autoplay", true),
                choice("Offer the next episode", "How long before the end its card comes up.", "upnextAt", &[("25", "25 s before the end"), ("45", "45 s before the end"), ("60", "60 s before the end")], 0),
                choice("Countdown", "How long the card waits before it starts.", "countdown", &[("5", "5 s"), ("8", "8 s"), ("15", "15 s")], 1),
                choice("Intros and recaps", "For episodes whose intro is known.", "skip", &[("button", "Show a Skip button"), ("auto", "Skip by themselves"), ("off", "Leave them")], 0),
                choice("When you come back", "To a title you did not finish.", "resume", &[("resume", "Go on where you stopped"), ("over", "Start over")], 0),
                choice("Right-hand time", "At the end of the scrubber.", "timeDisplay", &[("left", "Time left"), ("total", "Whole length")], 0),
                toggle("Pause board", "The title and time left while paused.", "pauseBoard", true),
                choice("Controls hide after", "With no press.", "controlsHide", &[("2", "2 s"), ("3.5", "3.5 s"), ("6", "6 s")], 1),
                toggle("Clock", "The time, and when this ends, in the player.", "clock", true),
                plain("Trakt", "Adds the films and episodes you watch to your Trakt history".to_string(), "Open", Kind::Track("trakt")),
                plain("Simkl", "Adds the films and episodes you watch to your Simkl history".to_string(), "Open", Kind::Track("simkl")),
                plain("Buffer ahead", "The app fetches the stream ahead into memory, so a slow moment does not stop the film.".to_string(), if account::device("buffer") == "off" { "Off" } else { "On" }, Kind::Buffer),
            ]
            .into_iter()
            .chain(self.rows_of(10, sv))
            .collect(),
            1 => vec![
                plain("Watch party", "Watch with friends on other devices: the same moment, in step. Start one from the player, or join with a code.".to_string(), "Join", Kind::Party),
                shown_toggle("Share my stream", "When you host, friends play your link · Off: each plays the same file from their own add-ons, and your link (with any debrid key in it) stays here", "partyShare"),
            ],
            4 => vec![
                choice("Order streams", "Within each add-on", "streamSort", &[("listed", "As listed"), ("quality", "Best quality first"), ("size", "Smallest first")], 0),
                choice("Minimum quality", "Rows below it are hidden · Rows that do not say stay", "minRes", &[("any", "Any"), ("720", "720p"), ("1080", "1080p"), ("2160", "4K")], 0),
                choice("Play the best stream by itself", "Skips the list", "autoPick", &[("off", "Off"), ("same", "Same as last time"), ("first", "First stream")], 0),
                choice("Wait for add-ons before choosing", "How long a slow add-on gets before the pick is made", "pickWait", &[("3", "3 s"), ("6", "6 s"), ("10", "10 s")], 1),
            ],
            2 => vec![
                shown("Featured carousel", "The full-bleed showcase at the top of Home", "hero", true),
                choice("Featured changes every", "How often the carousel moves on by itself", "heroInterval", &[("off", "Off"), ("6", "6 s"), ("10", "10 s"), ("20", "20 s")], 2),
                // Chosen rows (picked on another device) is shown as it is and left alone: this TV cannot choose rows.
                if prefs::text(p, "heroMode") == "rows" || !matches!(prefs::text(p, "heroSource").as_str(), "" | "first" | "all") {
                    plain("Featured from", "Which rows feed the carousel · Chosen rows are picked on your phone or computer".to_string(), "Chosen rows", Kind::Info)
                } else {
                    choice("Featured from", "Which rows feed the carousel", "heroSource", &[("first", "First row"), ("all", "All rows")], 0)
                },
            ],
            10 => {
                let style = sv.sub_style.lock().map(|d| Style::from(&d)).unwrap_or_default();
                let looks = [("Size", subs::SIZES[style.size].1), ("Colour", subs::COLORS[style.color].1), ("Background", subs::BGS[style.bg].1), ("Edge", subs::EDGES[style.edge].1), ("Position", subs::POSITIONS[style.pos].1), ("Bold", if style.bold { "On" } else { "Off" })];
                let mut rows = vec![
                    choice("Subtitles when a video starts", "Off, only when there are some in your language, or always.", "subStart", &[("off", "Off"), ("pref", "In your language"), ("always", "Always")], 0),
                    lang("Subtitle language", "Listed first, and the one that comes on by itself.", "subLang"),
                    lang("Second subtitle language", "Used when the first has none.", "subLang2"),
                    lang("Sound language", "Chosen when a stream has several sound tracks.", "audioLang"),
                ];
                rows.extend(looks.iter().enumerate().map(|(i, (name, value))| plain(*name, "Subtitles on this TV.".to_string(), value, Kind::Look(i))));
                rows
            }
            5 => vec![plain("Your add-ons", format!("{} in use. Add, remove, switch off or reorder them.", sv.addons.len()), "Open", Kind::Addons)],
            _ => vec![
                plain("Support Nebula", "Every feature stays free for everyone. Supporting keeps the sync server and the site running.".to_string(), "Open", Kind::Support),
                plain("Nebula Beta", match crate::update::newer() {
                    Some(v) => crate::update::words(&v),
                    None => "The native Nebula for this TV: drawn by its graphics chip, without a browser.".to_string(),
                }, concat!("Version ", env!("CARGO_PKG_VERSION")), Kind::Info),
                plain("Graphics", crate::gl::string(crate::gl::RENDERER), "", Kind::Info),
                plain("Screen", format!("Drawn at {} by {}.", sv.w as i32, sv.h as i32), "", Kind::Info),
            ],
        }
    }

    fn act(&mut self, sv: &Services) -> Nav {
        let rows = self.rows(sv);
        let Some(row) = self.row.and_then(|i| rows.get(i)) else { return Nav::Stay };
        match &row.kind {
            Kind::Choice(key, list, default) => {
                let now = prefs::text(&sv.prefs, key);
                let at = list.iter().position(|(v, _)| *v == now).unwrap_or(*default);
                prefs::set(&sv.agent, &sv.prefs, key, json!(list[(at + 1) % list.len()].0));
            }
            Kind::Toggle(key, default) | Kind::Shown(key, default) => {
                let on = prefs::get(&sv.prefs, key).as_bool().unwrap_or(*default);
                prefs::set(&sv.agent, &sv.prefs, key, Value::Bool(!on));
            }
            Kind::Lang(key) => {
                let code = prefs::text(&sv.prefs, key);
                self.choosing = Some((key, prefs::LANGS.iter().position(|(_, c)| *c == code).unwrap_or(0)));
            }
            Kind::Look(i) => {
                let mut style = sv.sub_style.lock().map(|d| Style::from(&d)).unwrap_or_default();
                match i {
                    0 => style.size = (style.size + 1) % subs::SIZES.len(),
                    1 => style.color = (style.color + 1) % subs::COLORS.len(),
                    2 => style.bg = (style.bg + 1) % subs::BGS.len(),
                    3 => style.edge = (style.edge + 1) % subs::EDGES.len(),
                    4 => style.pos = (style.pos + 1) % subs::POSITIONS.len(),
                    _ => style.bold = !style.bold,
                }
                subs::save_style(&sv.sub_style, &style);
            }
            Kind::SignIn => return Nav::Push(Box::new(SignIn::new(sv))),
            Kind::Profile(form) => return Nav::Push(Box::new(crate::nprofile::NProfile::new(sv, *form))),
            Kind::SignOut if sv.now < self.armed_until => {
                account::forget();
                return Nav::Reload;
            }
            Kind::SignOut => self.armed_until = sv.now + 4.0,
            Kind::Switch => return Nav::Push(Box::new(Who::new(sv))),
            Kind::AskWho => account::set_device("who_ask", if account::device("who_ask") == "0" { "1" } else { "0" }),
            Kind::Buffer => account::set_device("buffer", if account::device("buffer") == "off" { "auto" } else { "off" }),
            Kind::Addons => return Nav::Push(Box::new(Addons::new(sv))),
            Kind::Support => return Nav::Push(Box::new(crate::support::Support::new(sv))),
            Kind::Manage => return Nav::Push(Box::new(crate::profiles::Profiles::new())),
            Kind::Party => return Nav::Push(Box::new(crate::party::join::Join::new(sv))),
            Kind::Track(svc) => return Nav::Push(Box::new(crate::track::connect::Connect::new(svc, sv))),
            Kind::Info => {}
        }
        Nav::Stay
    }
}

impl Screen for Settings {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Here(crate::rail::Entry::Settings)
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        self.held = false;
        if let Some((key, at)) = self.choosing {
            // Three columns of languages.
            let (n, per) = (prefs::LANGS.len(), prefs::LANGS.len().div_ceil(3));
            match b {
                Button::Back | Button::Exit => self.choosing = None,
                Button::Up if at % per > 0 => self.choosing = Some((key, at - 1)),
                Button::Down if at % per + 1 < per && at + 1 < n => self.choosing = Some((key, at + 1)),
                Button::Left if at >= per => self.choosing = Some((key, at - per)),
                Button::Right if at + per < n => self.choosing = Some((key, at + per)),
                Button::Ok => {
                    prefs::set(&sv.agent, &sv.prefs, key, json!(prefs::LANGS[at].1));
                    self.choosing = None;
                }
                _ => {}
            }
            return Nav::Stay;
        }
        let count = self.rows(sv).len();
        match (self.row, b) {
            (None, Button::Back | Button::Exit) => return Nav::Pop,
            (None, Button::Left) => return Nav::Rail,
            (None, Button::Up) if self.group > 0 => (self.group, self.scroll) = (self.group - 1, 0.0),
            (None, Button::Down) if self.group + 1 < GROUPS.len() => (self.group, self.scroll) = (self.group + 1, 0.0),
            (None, Button::Right | Button::Ok) if count > 0 => self.row = Some(0),
            (Some(_), Button::Back | Button::Exit | Button::Left) => self.row = None,
            (Some(i), Button::Up) if i > 0 => self.row = Some(i - 1),
            (Some(i), Button::Down) if i + 1 < count => self.row = Some(i + 1),
            (Some(_), Button::Ok | Button::Right) => return self.act(sv),
            _ => {}
        }
        Nav::Stay
    }

    fn update(&mut self, dt: f32, sv: &Services) -> bool {
        // A long group scrolls to keep the focused row in sight.
        let target = if self.held { self.scroll } else { self.row.map_or(0.0, |i| ((i as f32 - 8.0) * PITCH).max(0.0)) };
        crate::ui::spring(&mut self.scroll, &mut self.glide, target, crate::ui::GLIDE, dt) | (sv.now < self.armed_until)
    }

    fn pump(&mut self, _r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        if sv.now - self.looked < 1.0 {
            return false;
        }
        self.looked = sv.now;
        let now = account::load_creds().map(|c| c.name);
        let changed = now != self.account;
        self.account = now;
        changed
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        let (_, name, lead, _) = GROUPS[self.group];
        // The console: a faint panel with a hairline edge (`html.tv #setConsole`).
        r.rrect(106.0 * s, 26.0 * s, 1774.0 * s, 1028.0 * s, 28.0 * s, [255, 255, 255, 8]);
        r.ring(106.0 * s, 26.0 * s, 1774.0 * s, 1028.0 * s, 28.0 * s, (1.0 * s).max(1.0), theme::HAIR);
        self.draw_menu(r, t, s);
        // The pane: the group's title, what it is about, its rows over hairlines.
        t.draw(r, crate::text::BOLD, px(40.0, s), PANE_X * s, (61.0 + 40.2) * s, name, INK);
        let lead = t.ellipsis(REGULAR, px(19.0, s), lead, PANE_W * s, false);
        t.draw(r, REGULAR, px(19.0, s), PANE_X * s, (119.0 + 20.5) * s, &lead, INK2);
        let rows = self.rows(sv);
        r.clip(Some([PANE_X * s - 8.0, (ROWS_Y - 8.0) * s, PANE_W * s + 16.0, (1022.0 - ROWS_Y + 8.0) * s]));
        let mut y = ROWS_Y - self.scroll;
        for (i, row) in rows.iter().enumerate() {
            let pcard = matches!(row.kind, Kind::SignOut);
            let h = if pcard { 98.0 } else { PITCH };
            let top = y;
            y += h;
            if top > 1080.0 || top + h < 120.0 {
                continue;
            }
            let here = self.row == Some(i);
            let (a, b) = (top.max(ROWS_Y - 8.0), (top + h).min(1022.0));
            crate::point::spot(PANE_X * s, a * s, PANE_W * s, (b - a) * s, crate::point::id(ROW, i as u64));
            if pcard {
                self.draw_pcard(r, t, s, top, row, here);
                continue;
            }
            r.fill(PANE_X * s, top * s, PANE_W * s, (1.0 * s).max(1.0), theme::HAIR);
            let nw = t.draw(r, SEMIBOLD, px(19.0, s), PANE_X * s, (top + 18.0 + 19.1) * s, row.name, INK) / s;
            if row.device() == Some(true) && self.group != 7 {
                // `.set-dev`: the mark of a setting this TV keeps to itself.
                let mark = "THIS DEVICE";
                let w = t.width(MONO_WIDE, px(12.5, s), mark) / s + 18.0;
                let (mx, my) = (PANE_X + nw + 12.0, top + 18.0 + 1.0);
                r.ring(mx * s, my * s, w * s, 24.0 * s, 6.0 * s, (1.0 * s).max(1.0), theme::HAIR);
                t.draw(r, MONO_WIDE, px(12.5, s), (mx + 9.0) * s, (my + 3.0 + 12.6) * s, mark, INK3);
            }
            let sub = t.ellipsis(REGULAR, px(16.0, s), &row.sub, (PANE_W - 300.0) * s, false);
            t.draw(r, REGULAR, px(16.0, s), PANE_X * s, (top + 18.0 + 26.7 + 16.1) * s, &sub, INK2);
            if !row.value.is_empty() {
                // The value as the og's text button (`.textbtn`), lit with a soft ring.
                let info = matches!(row.kind, Kind::Info);
                let value = t.ellipsis(MEDIUM, px(17.0, s), &row.value, 330.0 * s, false);
                let w = t.width(MEDIUM, px(17.0, s), &value) / s + 20.0;
                let (vx, vy) = (PANE_X + PANE_W - w, top + h / 2.0 - 20.0);
                if here && !info {
                    r.rrect(vx * s, vy * s, w * s, 40.0 * s, 20.0 * s, theme::FILL);
                    r.ring((vx - 4.0) * s, (vy - 4.0) * s, (w + 8.0) * s, 48.0 * s, 24.0 * s, 4.0 * s, [255, 255, 255, 89]);
                }
                t.draw(r, MEDIUM, px(17.0, s), (vx + 10.0) * s, (vy + 9.0 + 17.1) * s, &value, if here && !info { INK } else if info { INK3 } else { INK2 });
            } else if here {
                r.ring((PANE_X - 8.0) * s, (top + 4.0) * s, (PANE_W + 16.0) * s, (h - 8.0) * s, 14.0 * s, 3.0 * s, WHITE);
            }
        }
        r.clip(None);

        let Some((key, at)) = self.choosing else { return };
        r.fill(0.0, 0.0, 1920.0 * s, 1080.0 * s, [0, 0, 0, 252]);
        crate::point::cover_all(1920.0 * s, 1080.0 * s);
        let title = match key {
            "subLang" => "Subtitle language",
            "subLang2" => "Second subtitle language",
            _ => "Sound language",
        };
        theme::header(r, t, s, "", title);
        let per = prefs::LANGS.len().div_ceil(3);
        let current = prefs::text(&sv.prefs, key);
        for (i, (name, code)) in prefs::LANGS.iter().enumerate() {
            let (x, y) = (theme::LEFT - 18.0 + (i / per) as f32 * 560.0, 196.0 + (i % per) as f32 * 50.0);
            let (lit, on) = (i == at, *code == current);
            if lit {
                r.rrect(x * s, y * s, 520.0 * s, 46.0 * s, 23.0 * s, theme::L2);
                r.ring((x - 3.0) * s, (y - 3.0) * s, 526.0 * s, 52.0 * s, 26.0 * s, 3.0 * s, WHITE);
            }
            crate::point::spot(x * s, y * s, 520.0 * s, 46.0 * s, crate::point::id(LANG, i as u64));
            t.draw(r, MEDIUM, px(theme::SMALL, s), (x + 40.0) * s, (y + 31.0) * s, name, if lit || on { INK } else { INK2 });
            if on {
                crate::vicon::draw(r, &crate::vicon::CHECK, (x + 20.0) * s, (y + 23.0) * s, 18.0 * s, INK);
            }
        }
    }

    fn hover(&mut self, id: u64, sv: &Services) -> bool {
        let i = crate::point::n(id) as usize;
        let before = (self.group, self.row, self.choosing);
        match (crate::point::zone(id), self.choosing) {
            (LANG, Some((key, _))) if i < prefs::LANGS.len() => self.choosing = Some((key, i)),
            (GROUP, None) if i < GROUPS.len() => (self.group, self.row, self.scroll) = (i, None, 0.0),
            (ROW, None) if i < self.rows(sv).len() => (self.row, self.held) = (Some(i), true),
            _ => {}
        }
        before != (self.group, self.row, self.choosing)
    }

    /// A click on a group only shows it (OK there would also step into its rows).
    fn click(&mut self, id: Option<u64>, sv: &Services) -> Nav {
        let Some(id) = id else { return Nav::Stay };
        self.hover(id, sv);
        if crate::point::zone(id) == GROUP {
            return Nav::Stay;
        }
        let held = self.held;
        let nav = self.key(Button::Ok, sv);
        self.held = held;
        nav
    }
}

/// The pointer spots: the groups, the rows of the chosen group, the languages while one is chosen.
const GROUP: u64 = 1;
const ROW: u64 = 2;
const LANG: u64 = 3;

impl Settings {
    /// The menu down the console's left (`.con-nav`): group labels, and an entry each (`.con-item`): a pill with
    /// its icon, its name and a chevron; the shown group's lighter, the focused one in a white ring.
    fn draw_menu(&self, r: &mut Renderer, t: &mut Text, s: f32) {
        let mut y = 61.0;
        for (i, (label, name, _, icon)) in GROUPS.iter().enumerate() {
            if !label.is_empty() {
                if i > 0 {
                    y += 10.0;
                }
                t.draw(r, crate::text::LABEL, px(14.0, s), 153.0 * s, (y + 14.1) * s, &label.to_uppercase(), INK3);
                y += 18.0 + 12.0;
            }
            let (here, focused) = (i == self.group, i == self.group && self.row.is_none() && self.choosing.is_none());
            let (x, w, h) = (141.0, 400.0, 67.0);
            r.rrect(x * s, y * s, w * s, h * s, h / 2.0 * s, if here || focused { [255, 255, 255, 23] } else { [255, 255, 255, 10] });
            if focused {
                r.ring((x - 3.0) * s, (y - 3.0) * s, (w + 6.0) * s, (h + 6.0) * s, (h / 2.0 + 3.0) * s, 3.0 * s, WHITE);
            }
            let ink = if here { INK } else { INK2 };
            crate::vicon::draw(r, icon, (167.0 + 13.0) * s, (y + h / 2.0) * s, 26.0 * s, ink);
            t.draw(r, SEMIBOLD, px(21.0, s), 211.0 * s, (y + 20.0 + 21.1) * s, name, ink);
            crate::vicon::draw(r, &crate::vicon::CHEVRON, (x + w - 36.0) * s, (y + h / 2.0) * s, 20.0 * s, INK3);
            crate::point::spot(x * s, y * s, w * s, h * s, crate::point::id(GROUP, i as u64));
            y += h + 14.0;
        }
    }

    /// The profile's card at the top of Profile (`.pcard`): its initial in a circle, its name, what pressing does.
    fn draw_pcard(&self, r: &mut Renderer, t: &mut Text, s: f32, y: f32, row: &Row, here: bool) {
        let (x, w, h) = (PANE_X, PANE_W, 98.0);
        r.rrect(x * s, y * s, w * s, h * s, 18.0 * s, [255, 255, 255, 10]);
        r.ring(x * s, y * s, w * s, h * s, 18.0 * s, (1.0 * s).max(1.0), theme::HAIR);
        if here {
            r.ring((x - 3.0) * s, (y - 3.0) * s, (w + 6.0) * s, (h + 6.0) * s, 21.0 * s, 3.0 * s, WHITE);
        }
        let name = self.account.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| "Your profile".into());
        r.rrect((x + 21.0) * s, (y + 17.0) * s, 64.0 * s, 64.0 * s, 32.0 * s, [99, 99, 102, 255]);
        let l: String = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_default();
        let lw = t.width(crate::text::BOLD, px(26.0, s), &l) / s;
        t.draw(r, crate::text::BOLD, px(26.0, s), (x + 53.0 - lw / 2.0) * s, (y + 49.0 + 9.5) * s, &l, WHITE);
        t.draw(r, SEMIBOLD, px(21.0, s), (x + 101.0) * s, (y + 23.0 + 21.1) * s, &name, INK);
        t.draw(r, REGULAR, px(16.0, s), (x + 101.0) * s, (y + 53.0 + 16.1) * s, &row.value, INK2);
        crate::vicon::draw(r, &crate::vicon::CHEVRON, (x + w - 30.0) * s, (y + h / 2.0) * s, 18.0 * s, INK3);
    }
}
