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

pub(super) struct Opened {
    pub made: Option<Session>,
    pub held: Option<Handle>,
    pub relayed: Option<crate::ahead::relay::RelayHandle>,
    pub player: Result<media::Player, String>,
}

/// Opens `play`. `feed`: whether a DASH stream may be handed over frame by frame.
pub(super) fn open(play: &Play, sv: &Services, resume_ms: Option<i64>, feed: bool) -> Opened {
    let screen = (sv.w as i32, sv.h as i32);
    let (clean, keys) = crate::dash::keys_of(&play.url, &play.keys);
    let hls = clean.split(['?', '#']).next().unwrap_or("").to_lowercase().ends_with(".m3u8");
    // HLS is tried by the DASH engine first (live fMP4 HLS kills the TV's own player); what the TV reads itself
    // the engine hands back, and it goes to the relay from then on.
    let dash = crate::dash::is_dash(&clean) || !keys.is_empty() || (hls && !crate::dash::hls::for_relay(&clean));
    let made = sv.engine.as_ref().filter(|_| dash).map(|e| crate::dash::start(e, &clean, keys, play.headers.clone(), &prefs::lang(&sv.prefs, "audioLang"), feed, resume_ms.map(|ms| ms as f64 / 1000.0)));
    // Other HLS goes through the app's relay: it sends a server's headers (the TV cannot) and decrypts AES-128 pieces
    // (the TV's own player dies on those); plain pieces still go straight from their server to the TV.
    let relayed = sv.engine.as_ref().filter(|_| made.is_none() && hls).map(|e| e.relay(&play.url, play.headers.clone()));
    let held = sv.engine.as_ref().filter(|_| made.is_none() && relayed.is_none() && crate::account::device("buffer") != "off").and_then(|e| e.open(&play.url, play.headers.clone(), crate::ahead::budget()));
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
