//! Playing a stream. The television decodes and shows the picture on a layer
//! under the window; this screen draws the controls over it (the web player's
//! layout), follows what the TV reports, notes where the viewer is, shows
//! subtitles, offers to skip an intro and moves on to the next episode.
mod chapters;
mod choose;
mod draw;
mod fit;
use fit::FITS;
mod keys;
mod next;
mod open;
pub use open::{cool, warm};
mod save;
mod party;
mod party_panel;
mod tracking;
mod pictures;
mod own;
mod panel;
mod pointer;
mod quality;
mod react;
mod rescue;
mod ticks;

use crate::addon::Episode;
use crate::media::{self, Event};
use crate::play::Play;
use crate::prefs;
use crate::progress;
use crate::render::Renderer;
use crate::skip::{self, Segments};
use crate::subs::{self, Cue, Track};
use crate::text::Text;
use crate::ui::{Button, Nav, Screen, Services};
use std::sync::mpsc::{channel, Receiver};

/// Where the viewer is goes to the account this often while playing.
const SAVE_EVERY: f32 = 30.0;
pub const RATES: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
/// The sleep timer's choices, in minutes; the last one stops at the end of what is playing.
const SLEEPS: [(&str, u32); 6] = [("Off", 0), ("15 minutes", 15), ("30 minutes", 30), ("45 minutes", 45), ("1 hour", 60), ("End of this", u32::MAX)];
/// A press on left or right is acted on this long after the last one, so several add up to one jump.
const SCRUB_REST: f32 = 0.7;
/// Anything shorter than this, played as a film or an episode, is a stand-in clip.
pub(super) const STAND_IN_MS: i64 = 150_000;

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Subtitles,
    Quality,
    Audio,
    Speed,
    Picture,
    Chapters,
    Party,
    Sleep,
    Next,
}

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    /// The remote drives playback itself.
    Idle,
    /// The top row: 0 = the way back, 1 = about this stream.
    Top(usize),
    Tool(usize),
}

struct Subs {
    /// Every file offered, grouped by language, the preferred languages first.
    list: Vec<Track>,
    raw: Vec<Track>,
    rx: Receiver<Vec<Track>>,
    /// Add-ons that have not answered yet.
    waiting: usize,
    asked_at: f32,
    /// The file on screen (its place in `list`).
    on: Option<usize>,
    /// A subtitle track of the file itself that the TV is showing.
    inner: Option<usize>,
    cues: Vec<Cue>,
    loading: Option<(usize, Receiver<Option<Vec<Cue>>>)>,
    /// Milliseconds the lines are held back (negative: brought forward).
    offset: i64,
    /// The automatic choice is made, or the viewer chose first.
    settled: bool,
    /// The viewer chose (Off included): nothing is chosen for them after that.
    chose: bool,
    /// Files tried by the automatic choice that would not load.
    tried: usize,
    note: (String, f32),
    /// What was last drawn, to know when the lines change.
    drawn: (i64, usize),
}

pub struct PlayerScreen {
    play: Play,
    player: Result<media::Player, String>,
    /// The stream held ahead in memory (declared after the player: the TV lets go first, then the memory).
    held: Option<crate::ahead::Handle>,
    /// An HLS stream passed through the app with its headers.
    relayed: Option<crate::ahead::relay::RelayHandle>,
    /// A DASH stream being put together by this app for the TV.
    made: Option<crate::dash::Session>,
    failed: Option<String>,
    /// When the TV reported the error, and where playback was: an error it plays on past is forgotten.
    failed_at: (f32, i64),
    opened: Option<f32>,
    started: bool,
    paused: bool,
    buffering: bool,
    ended: bool,
    pos_ms: i64,
    /// When `pos_ms` was last heard, to count on from it between reports.
    pos_at: f32,
    dur_ms: Option<i64>,
    /// Where to go on from, used once playback starts.
    resume_ms: Option<i64>,
    last: f32,
    chrome_until: f32,
    chrome_drawn: bool,
    saved_at: f32,
    audio: Vec<String>,
    audio_ix: usize,
    audio_settled: bool,
    rate_ix: usize,
    /// Subtitle tracks inside the file, as the TV names them.
    texts: Vec<String>,
    video: String,
    container: String,
    /// What the TV says it holds ahead of the picture, in milliseconds.
    tv_ahead_ms: i64,
    /// A live stream: no length, no place to jump to.
    live: bool,
    focus: Focus,
    /// An open list over the toolbar: which tool, and the highlighted row.
    menu: Option<(Tool, usize)>,
    info: bool,
    /// Presses on left and right adding up: where they lead, when the last came.
    scrub: Option<(i64, f32)>,
    subs: Subs,
    panel: Option<panel::Panel>,
    segments: Segments,
    /// The file's own subtitles and chapters, read by the app.
    own: own::Own,
    rescue: rescue::Rescue,
    tracking: tracking::Tracking,
    /// Jumps made here, and what was last said to the watch party: (paused, jumps).
    jumps: u32,
    said: (bool, u32),
    /// The Party tool's rows, as of the last frame.
    party_rows: Vec<String>,
    /// Watch-party reactions: the picker while it is up, and what rises over the picture.
    react: react::Reacts,
    /// The party's panel while it is up, and others' chat passing over the picture: (line, when).
    party_panel: Option<party_panel::Panel>,
    party_feed: Vec<(String, f32)>,
    /// This TV is a guest in a party (no Next, no skipping for everyone), and one where only the host steers.
    party_guest: bool,
    party_locked: bool,
    /// A guest has taken the party's place once (until then nothing of its own is said to the party).
    party_synced: bool,
    segments_rx: Receiver<Segments>,
    /// The intro or recap that was skipped by itself (its end), so it happens once.
    auto_skipped: f64,
    next_ep: Option<Episode>,
    up: next::Up,
    /// When the next episode's card came up, and when its countdown began.
    offered: Option<f32>,
    counting: Option<f32>,
    dismissed: bool,
    go_now: bool,
    /// When playback stops by itself, and "at the end of this".
    sleep_at: Option<f32>,
    sleep_end: bool,
    sleep_ix: usize,
    /// The picture size in force (a place in `FITS`).
    fit_ix: usize,
}

pub fn clock(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Where a jump of `by` milliseconds lands: never before the start, never in the last five seconds.
pub fn jump(pos: i64, by: i64, dur: Option<i64>) -> i64 {
    let to = (pos + by).max(0);
    dur.map_or(to, |d| to.min((d - 5000).max(0)))
}

pub fn rate_name(rate: f64) -> String {
    if rate == rate.trunc() {
        format!("{rate:.0}×")
    } else {
        format!("{rate}×")
    }
}

impl PlayerScreen {
    pub fn new(play: Play, sv: &Services) -> PlayerScreen {
        crate::dash::set_cap(0); // Quality starts on Auto for every stream, as in the web player
        crate::dash::set_audio(""); // and sound in the profile's language
        let resume_ms = if prefs::resume(&sv.prefs) && !play.fresh { sv.progress.lock().ok().and_then(|doc| progress::resume_at(&doc, &play.watch.kind, &play.watch.id)).map(|s| (s * 1000.0) as i64) } else { None };
        let open::Opened { made, held, relayed, player } = open::open(&play, sv, resume_ms, crate::fed::wanted());
        // A fed stream starts where it was left by itself; no jump is owed once it plays.
        let resume_ms = resume_ms.filter(|_| !made.as_ref().is_some_and(|m| m.frames.is_some()));
        let (tx, rx) = channel();
        let waiting = if play.watch.id.is_empty() { 0 } else { subs::fetch_list(sv.agent.clone(), &sv.addons, &play.watch.kind, &play.watch.id, tx) };
        let raw: Vec<Track> = play.subs.iter().map(|(lang, url)| Track { lang: subs::lang_name(lang), label: String::new(), url: url.clone(), addon: "This stream".into() }).collect();
        let (seg_tx, segments_rx) = channel();
        skip::fetch(sv.agent.clone(), &play.watch.id, seg_tx);
        let next_ep = play.next_episode().cloned();
        let (play_kind, play_id) = (play.watch.kind.clone(), play.watch.id.clone());
        let own = if made.is_some() { own::Own::default() } else { own::Own::later() };
        let mut me = PlayerScreen {
            play,
            player,
            held,
            relayed,
            made,
            failed: None,
            failed_at: (0.0, 0),
            opened: None,
            started: false,
            paused: false,
            buffering: false,
            ended: false,
            pos_ms: 0,
            pos_at: sv.now,
            dur_ms: None,
            resume_ms,
            last: sv.now,
            chrome_until: sv.now + prefs::controls_hide(&sv.prefs) + 1.5,
            chrome_drawn: false,
            saved_at: sv.now,
            audio: Vec::new(),
            audio_ix: 0,
            audio_settled: false,
            rate_ix: 2,
            texts: Vec::new(),
            video: String::new(),
            container: String::new(),
            tv_ahead_ms: 0,
            live: false,
            focus: Focus::Idle,
            menu: None,
            info: false,
            scrub: None,
            subs: Subs { list: Vec::new(), raw, rx, waiting, asked_at: sv.now, on: None, inner: None, cues: Vec::new(), loading: None, offset: 0, settled: false, chose: false, tried: 0, note: (String::new(), 0.0), drawn: (0, 0) },
            panel: None,
            segments: Segments::default(),
            own,
            rescue: Default::default(),
            jumps: 0,
            said: (false, 0),
            party_rows: Vec::new(),
            react: Default::default(),
            party_panel: None,
            party_feed: Vec::new(),
            party_guest: false,
            party_locked: false,
            party_synced: false,
            tracking: tracking::Tracking::new(&play_kind, &play_id, &sv.agent),
            segments_rx,
            auto_skipped: -1.0,
            next_ep,
            up: next::Up::Idle,
            offered: None,
            counting: None,
            dismissed: false,
            go_now: false,
            sleep_at: None,
            sleep_end: false,
            sleep_ix: 0,
            fit_ix: FITS.iter().position(|(k, _)| *k == prefs::text(&sv.prefs, "fit")).unwrap_or(0),
        };
        me.rank(sv);
        // A host that moves on (the next episode, another stream) takes the party with it.
        if let (Some(p), Some(d)) = (sv.party.lock().ok().as_mut().and_then(|g| g.as_mut()), crate::party::describe(&me.play, crate::prefs::get(&sv.prefs, "partyShare") != serde_json::Value::Bool(false))) {
            let key = |v: &serde_json::Value| (v["type"].as_str().map(str::to_string), v["id"].as_str().map(str::to_string), v["url"].as_str().map(str::to_string));
            if p.host && p.stream.as_ref().map(key) != Some(key(&d)) {
                p.switch(d);
            }
        }
        me
    }

    fn rank(&mut self, sv: &Services) {
        let on = self.subs.on.and_then(|i| self.subs.list.get(i)).map(|t| t.url.clone());
        self.subs.list = subs::rank(self.subs.raw.clone(), &[prefs::lang(&sv.prefs, "subLang"), prefs::lang(&sv.prefs, "subLang2")]);
        self.subs.on = on.and_then(|url| self.subs.list.iter().position(|t| t.url == url));
    }


    fn rate(&self) -> f64 {
        RATES[self.rate_ix]
    }

    /// Where playback is now: what the TV last said, counted on while it plays.
    fn live_ms(&self, now: f32) -> i64 {
        if !self.started || self.paused || self.buffering || self.ended {
            return self.pos_ms;
        }
        self.pos_ms + (((now - self.pos_at).clamp(0.0, 1.5) as f64) * 1000.0 * self.rate()) as i64
    }

    /// Jumps to `ms` and keeps the clock honest until the TV reports from there.
    fn seek(&mut self, ms: i64, now: f32) {
        (self.pos_ms, self.pos_at) = (ms, now);
        self.jumps += 1;
        if let Ok(p) = &mut self.player {
            p.seek(ms);
        }
    }
}

impl Screen for PlayerScreen {
    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        let nav = self.press(b, sv);
        if !matches!(nav, Nav::Stay) {
            self.track_stop(false, sv);
        }
        nav
    }

    fn update(&mut self, _dt: f32, sv: &Services) -> bool {
        let opened = *self.opened.get_or_insert(sv.now);
        let elapsed = ((sv.now - self.last) * 1000.0) as i64;
        self.last = sv.now;
        let mut was_started = self.started;
        let (mut fell, mut refit, mut said) = (false, false, None);
        let fed = self.fed();
        if let Ok(p) = &mut self.player {
            for e in p.poll() {
                fell |= fed && matches!(e, Event::Failed(_)) && !crate::fed::wanted();
                match e {
                    Event::Loaded => refit = true,
                    // A stream this app puts together has no length the TV could know: the manifest's is used.
                    Event::Duration(d) if self.made.is_none() => self.dur_ms = Some(d),
                    Event::Duration(_) => {}
                    Event::AudioTracks(names) => self.audio = names,
                    Event::TextTracks(names) => self.texts = names,
                    Event::Video(what) => {
                        self.video = what;
                        refit = true;
                    }
                    Event::Container(what) => self.container = what,
                    Event::Buffered(ms) => self.tv_ahead_ms = ms,
                    Event::Time(t) => {
                        (self.pos_ms, self.pos_at, self.started) = (t, sv.now, true);
                        // The TV calls some hiccups errors and plays on: two seconds of new picture clears one.
                        if self.failed.is_some() && sv.now - self.failed_at.0 > 1.0 && t > self.failed_at.1 + 2000 {
                            self.failed = None;
                        }
                    }
                    Event::Playing => {
                        refit |= !self.started;
                        (self.started, self.paused, self.buffering, self.pos_at) = (true, false, false, sv.now);
                        said = Some("start");
                    }
                    Event::Paused => (self.paused, said) = (true, Some("pause")),
                    Event::Buffering(on) => (self.buffering, self.pos_at) = (on, sv.now),
                    Event::Ended => self.ended = true,
                    // A fed stream that never showed a picture is played the other way (decided after this loop).
                    Event::Failed(_) if fell => {}
                    Event::Failed(why) => {
                        crate::log(&format!("media: the TV reported \"{why}\" at {}", clock(self.pos_ms)));
                        self.rescue.tv_error = Some((why, sv.now));
                    }
                }
            }
            if !p.reports() {
                // The plain player says nothing: keep our own clock, and give the TV a moment before the first play.
                if self.started && !self.paused {
                    (self.pos_ms, self.pos_at) = (self.pos_ms + elapsed, sv.now);
                }
                if !self.started && sv.now - opened > 1.5 {
                    self.started = true;
                    was_started = false;
                    p.play();
                }
            }
        }
        if fell {
            self.fall_back(sv);
        }
        self.judge(sv);
        if refit {
            self.apply_fit(sv);
        }
        if let Some(state) = said {
            self.track_want(state, sv);
        }
        if self.started && !was_started {
            crate::log(&format!("player: playing {:.1} s after opening, {}", sv.now - opened, if self.held.is_some() { "through the download-ahead engine" } else if self.fed() { "fed to the TV frame by frame by the DASH engine" } else if self.made.is_some() { "joined by the DASH engine" } else if self.relayed.is_some() { "through the app's relay" } else { "straight from its server" }));
            // The load was told where to start; a TV that began elsewhere is sent there by a jump.
            if let Some(at) = self.resume_ms.take() {
                if (self.pos_ms - at).abs() > 5000 {
                    self.seek(at, sv.now);
                }
            }
        }
        if let Some((live, total)) = self.made.as_ref().and_then(|m| m.shape.lock().ok().and_then(|s| *s)) {
            (self.live, self.dur_ms) = (live, total);
        }
        self.hand_back(sv);
        // A stream this app is putting together says so itself when it cannot go on.
        if let Some((why, true)) = self.made.as_ref().and_then(|m| m.status.lock().ok().map(|s| s.clone())) {
            if self.failed.is_none() {
                (self.failed, self.failed_at) = (Some(why), (sv.now, i64::MAX / 2));
            }
        }
        let rescuing = self.tick_rescue(sv);
        // Left and right presses that have come to rest become one jump.
        if let Some((to, at)) = self.scrub {
            if sv.now - at > SCRUB_REST {
                self.scrub = None;
                self.seek(to, sv.now);
            }
        }
        // Every ten seconds the log says how much is held (how the buffering is judged on a TV).
        if self.held.is_some() && (sv.now / 10.0) as i64 != ((sv.now - _dt) / 10.0) as i64 {
            if let Some(st) = self.held.as_ref().and_then(|h| h.stats()) {
                crate::log(&format!("ahead: {} held ahead ({} MB in memory), arriving at {:.1} Mb/s on {} lane(s), playing at {}", self.ahead_ms().map_or("?".to_string(), clock), st.held >> 20, st.speed as f64 * 8.0 / 1e6, st.lanes, clock(self.pos_ms)));
            }
        }
        self.tick_audio(sv);
        self.tick_subs(sv);
        self.tick_own(sv);
        self.tick_pictures(sv);
        self.tick_tracking(sv);
        // This TV's own play, pause or jump goes to the watch party (what the party asked for is not said back).
        if self.started && (self.paused, self.jumps) != self.said {
            self.said = (self.paused, self.jumps);
            self.party_say(sv);
        }
        self.party_rows = self.party_rows(sv);
        self.chapter_skips();
        self.tick_skip(sv);
        self.tick_next(sv);
        if (self.started && !self.paused && sv.now - self.saved_at > SAVE_EVERY) || (self.ended && self.saved_at >= 0.0) {
            self.save(sv);
            if self.ended {
                self.saved_at = -1.0; // the end is noted once
            }
        }
        // Frames are drawn while the controls show (their clock ticks), and once more when they go or the subtitle changes.
        let shown = self.controls_shown(sv.now) || self.offered.is_some() || self.panel.is_some() || self.skip_offer(sv).is_some() || sv.now < self.subs.note.1;
        let lines = self.sub_key(sv.now);
        let changed = shown != self.chrome_drawn || lines != self.subs.drawn;
        (self.chrome_drawn, self.subs.drawn) = (shown, lines);
        shown || changed || rescuing || self.react.busy(sv.now) | self.party_feed_busy(sv.now)
    }

    fn pump(&mut self, r: &mut Renderer, _t: &mut Text, _sv: &Services) -> bool {
        for mut p in self.own.retired.drain(..) {
            p.close(r);
        }
        crate::seekr::free_gone(r);
        let more = self.own.seekr.as_mut().is_some_and(|k| k.pump(r, _sv.now));
        self.own.pictures.as_mut().is_some_and(|p| p.upload(r)) || more
    }

    fn close(&mut self, r: &mut Renderer) {
        if let Some(p) = &mut self.own.pictures {
            p.close(r);
        }
        self.own.seekr = None;
        crate::seekr::free_gone(r);
    }

    fn wants(&mut self, sv: &Services) -> Nav {
        let nav = match self.tick_party(sv) {
            Nav::Stay => self.wants_next(sv),
            other => other,
        };
        if !matches!(nav, Nav::Stay) {
            self.track_stop(self.ended, sv);
        }
        nav
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        self.paint(r, t, sv);
        if self.failed.is_none() && self.player.is_ok() && self.panel.is_none() {
            self.paint_react(r, t, sv);
            self.paint_party(r, t, sv);
        }
    }

    fn see_through(&self) -> bool {
        self.player.is_ok() && self.failed.is_none()
    }

    fn pointed(&mut self, sv: &Services) -> bool {
        self.pointer_moved(sv)
    }

    fn hover(&mut self, id: u64, sv: &Services) -> bool {
        self.point_at(id, sv)
    }

    fn click(&mut self, id: Option<u64>, sv: &Services) -> Nav {
        self.click_at(id, sv)
    }
}

#[cfg(test)]
mod tests;
