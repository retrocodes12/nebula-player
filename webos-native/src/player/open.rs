//! Where a stream is played from. A DASH stream is read and decrypted by this
//! app and handed to the TV's decoders frame by frame, the way a browser plays
//! one (or, where that player is missing, joined into one stream the TV reads);
//! anything else is fetched ahead by this app unless the viewer switched that off.
use super::PlayerScreen;
use crate::ahead::Handle;
use crate::dash::Session;
use crate::media;
use crate::play::Play;
use crate::prefs;
use crate::ui::Services;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub(super) struct Opened {
    pub made: Option<Session>,
    pub held: Option<Handle>,
    pub relayed: Option<crate::ahead::relay::RelayHandle>,
    pub player: Result<media::Player, String>,
}

/// A stream the launch card chose, already being fetched while the card says so: its player takes it over.
struct Warm {
    url: String,
    at: Instant,
    made: Option<Session>,
    held: Option<Handle>,
}

static WARM: Mutex<Option<Warm>> = Mutex::new(None);

/// How `play` reaches the TV: (the address with its keys taken off, the keys, an HLS list, made by the DASH engine).
fn way(play: &Play) -> (String, crate::dash::Keys, bool, bool) {
    let (clean, keys) = crate::dash::keys_of(&play.url, &play.keys);
    let hls = clean.split(['?', '#']).next().unwrap_or("").to_lowercase().ends_with(".m3u8");
    // HLS is tried by the DASH engine first (live fMP4 HLS kills the TV's own player); what the TV reads itself
    // the engine hands back, and it goes to the relay from then on.
    let dash = crate::dash::is_dash(&clean) || !keys.is_empty() || (hls && !crate::dash::hls::for_relay(&clean));
    (clean, keys, hls, dash)
}

/// Starts fetching `play` before its player opens (the launch card's "Playing …" moment, which was a wait): the
/// engine follows the link's redirects and fills its first blocks, or the DASH engine reads the manifest and the
/// first pieces. Not for the frame-fed way (it starts where the film was left, known only to the player).
pub fn warm(play: &Play, sv: &Services) {
    let Some(e) = sv.engine.as_ref() else { return };
    let (clean, keys, hls, dash) = way(play);
    let mut w = Warm { url: play.url.clone(), at: Instant::now(), made: None, held: None };
    if dash && !crate::fed::wanted() {
        crate::dash::set_cap(0);
        crate::dash::set_audio("");
        w.made = Some(crate::dash::start(e, &clean, keys, play.headers.clone(), &prefs::lang(&sv.prefs, "audioLang"), false, None));
    } else if !dash && !hls && crate::account::device("buffer") != "off" {
        w.held = e.open(&play.url, play.headers.clone(), crate::ahead::budget());
    }
    if w.made.is_some() || w.held.is_some() {
        crate::log("player: fetching the chosen stream while the card says so");
        *WARM.lock().unwrap_or_else(|e| e.into_inner()) = Some(w);
    }
}

/// The viewer took over from the card: what was fetched for its choice is let go.
pub fn cool() {
    WARM.lock().unwrap_or_else(|e| e.into_inner()).take();
}

/// What was fetched ahead for `url`, if that is what opens now (anything else is let go).
fn take_warm(url: &str) -> Option<Warm> {
    let w = WARM.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    (w.url == url && w.at.elapsed() < Duration::from_secs(15)).then_some(w)
}

/// Opens `play`. `feed`: whether a DASH stream may be handed over frame by frame.
pub(super) fn open(play: &Play, sv: &Services, resume_ms: Option<i64>, feed: bool) -> Opened {
    let screen = (sv.w as i32, sv.h as i32);
    let (clean, keys, hls, dash) = way(play);
    let (warm_made, warm_held) = take_warm(&play.url).map_or((None, None), |w| (w.made.filter(|_| !feed), w.held));
    if warm_made.is_some() || warm_held.is_some() {
        crate::log("player: taking over the stream fetched while the card showed");
    }
    let made = warm_made.or_else(|| sv.engine.as_ref().filter(|_| dash).map(|e| crate::dash::start(e, &clean, keys, play.headers.clone(), &prefs::lang(&sv.prefs, "audioLang"), feed, resume_ms.map(|ms| ms as f64 / 1000.0))));
    // Other HLS goes through the app's relay: it sends a server's headers (the TV cannot) and decrypts AES-128 pieces
    // (the TV's own player dies on those); plain pieces still go straight from their server to the TV.
    let relayed = sv.engine.as_ref().filter(|_| made.is_none() && hls).map(|e| e.relay(&play.url, play.headers.clone()));
    let held = warm_held.or_else(|| sv.engine.as_ref().filter(|_| made.is_none() && relayed.is_none() && crate::account::device("buffer") != "off").and_then(|e| e.open(&play.url, play.headers.clone(), crate::ahead::budget())));
    let player = match &made {
        Some(m) if m.frames.is_some() => media::Player::open_fed(m, screen),
        _ => {
            let source = made.as_ref().and_then(|m| m.handle.as_ref()).map(|h| h.url.as_str()).or(relayed.as_ref().map(|r| r.url.as_str())).or(held.as_ref().map(|h| h.url.as_str())).unwrap_or(play.url.as_str());
            media::Player::open(source, screen, resume_ms.filter(|_| made.is_none()))
        }
    };
    if let Err(e) = &player {
        crate::log(&format!("media: {e}"));
    }
    Opened { made, held, relayed, player }
}

impl PlayerScreen {
    /// Whether this stream is being handed to the TV frame by frame.
    pub(super) fn fed(&self) -> bool {
        self.made.as_ref().is_some_and(|m| m.frames.is_some())
    }

    /// An HLS stream the engine handed back (the TV reads it itself): opened again through the relay.
    pub(super) fn hand_back(&mut self, sv: &Services) {
        if !self.made.as_ref().is_some_and(|m| m.handed_back.load(std::sync::atomic::Ordering::Relaxed)) {
            return;
        }
        crate::log("player: this HLS stream is read by the TV itself, through the relay");
        self.player = Err(String::new());
        self.made = None;
        let o = open(&self.play, sv, self.resume_ms, false);
        (self.made, self.held, self.relayed, self.player) = (o.made, o.held, o.relayed, o.player);
        (self.started, self.failed, self.opened, self.buffering) = (false, None, None, false);
    }

    /// The frame-fed way showed nothing on this TV: the stream is opened again the joined way.
    pub(super) fn fall_back(&mut self, sv: &Services) {
        crate::log("player: the frame-fed way did not play here, opening the joined stream instead");
        // The decoder is given back before it is asked for again.
        self.player = Err(String::new());
        self.made = None;
        let o = open(&self.play, sv, None, false);
        (self.made, self.held, self.relayed, self.player) = (o.made, o.held, o.relayed, o.player);
        (self.started, self.failed, self.opened, self.buffering) = (false, None, None, false);
    }
}
