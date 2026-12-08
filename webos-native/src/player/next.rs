//! The next episode: found in the same release while this one ends, offered on
//! a card, started by itself after a countdown when the settings say so.
use super::PlayerScreen;
use crate::addon::{self, StreamReply};
use crate::play::{self, Play};
use crate::prefs;
use crate::progress::Watch;
use crate::streams::Streams;
use crate::ui::{Nav, Services};
use std::sync::mpsc::{channel, Receiver};

pub(super) enum Up {
    Idle,
    /// The add-ons are being asked for the next episode's streams.
    Asking(Receiver<StreamReply>),
    /// The same release was found.
    Ready(Box<Play>),
    /// It was not: the viewer picks from the list.
    Choose,
}

/// How long before the end the add-ons are asked, ahead of the card.
const HEAD_START: f64 = 30.0;

impl PlayerScreen {
    pub(super) fn tick_next(&mut self, sv: &Services) {
        let Some(ep) = self.next_ep.clone() else { return };
        if !self.started || self.sleep_end || self.stand_in() {
            return;
        }
        let pos = self.live_ms(sv.now) as f64 / 1000.0;
        // A stream whose length the TV never told is never "nearly over": only the viewer's own press moves on.
        let left = self.dur_ms.map_or(f64::MAX, |dur| dur as f64 / 1000.0 - pos);
        let offer_at = prefs::upnext_at(&sv.prefs);
        let due = left <= offer_at || self.segments.in_outro(pos) || self.ended;
        if matches!(self.up, Up::Idle) && (left <= offer_at + HEAD_START || due || self.go_now) {
            let (tx, rx) = channel();
            addon::fetch_streams(sv.agent.clone(), &sv.addons, &self.play.watch.kind, &ep.id, tx);
            self.up = Up::Asking(rx);
        }
        let mut found = None;
        if let Up::Asking(rx) = &self.up {
            while let Ok(reply) = rx.try_recv() {
                match reply {
                    // Only the add-on this stream came from can hold its twin.
                    StreamReply::From(name, rows) if name == self.play.sig.addon => {
                        found = Some(match play::twin(&rows, &self.play.sig) {
                            Some(i) => Up::Ready(Box::new(self.play.following(&ep, &rows[i]))),
                            None => Up::Choose,
                        });
                    }
                    StreamReply::From(..) => {}
                    StreamReply::Done => {
                        found.get_or_insert(Up::Choose);
                    }
                }
            }
        }
        if let Some(state) = found {
            self.up = state;
        }
        if due && self.offered.is_none() && !self.dismissed {
            self.offered = Some(sv.now);
        }
        if self.offered.is_some() && self.counting.is_none() && matches!(self.up, Up::Ready(_)) && prefs::autoplay(&sv.prefs) {
            self.counting = Some(sv.now);
        }
    }

    /// Seconds until the next episode starts by itself, while its countdown runs.
    pub(super) fn count_left(&self, sv: &Services) -> Option<f32> {
        self.counting.map(|from| (prefs::countdown(&sv.prefs) - (sv.now - from)).max(0.0))
    }

    pub(super) fn wants_next(&mut self, sv: &Services) -> Nav {
        // A "not ready yet" clip in place of the film (a debrid service still fetching it): back to the list at once,
        // which plays the next stream when it chose this one by itself.
        if self.started && self.stand_in() && !self.live {
            crate::log("player: a stand-in clip, not the film: back to the list");
            crate::streams::note_brief(&self.play.url, &self.play.watch.id);
            return Nav::Pop;
        }
        if self.sleep_at.is_some_and(|at| sv.now >= at) {
            self.save(sv);
            return Nav::Pop;
        }
        let ready = matches!(self.up, Up::Ready(_));
        let asked = !matches!(self.up, Up::Idle | Up::Asking(_));
        // The viewer said "now" (and the answer is in), or the countdown ran out.
        if (self.go_now && asked) || (ready && self.count_left(sv) == Some(0.0)) {
            return self.go_next(sv);
        }
        if self.ended {
            // Nothing follows, or the viewer waved it away: back to where they came from.
            if self.next_ep.is_none() || self.dismissed || self.sleep_end || self.stand_in() {
                return Nav::Pop;
            }
            // It is over and there is no twin: on to the next episode's list.
            if matches!(self.up, Up::Choose) && prefs::autoplay(&sv.prefs) {
                return self.go_next(sv);
            }
        }
        Nav::Stay
    }

    /// Leaves this episode as watched and opens the next: playing when its stream is known, else its list.
    fn go_next(&mut self, sv: &Services) -> Nav {
        let Some(ep) = self.next_ep.take() else { return Nav::Pop };
        if let Some(dur) = self.dur_ms {
            crate::progress::note(&sv.agent, &sv.progress, &self.play.watch, dur as f64 / 1000.0, dur as f64 / 1000.0);
        }
        // The TV has one decoder: this playback is closed before the next is opened.
        self.player = Err(String::new());
        self.held = None;
        self.relayed = None;
        self.made = None;
        match std::mem::replace(&mut self.up, Up::Idle) {
            Up::Ready(play) => Nav::Replace(Box::new(PlayerScreen::new(*play, sv))),
            _ => {
                let watch = Watch { id: ep.id.clone(), ..self.play.watch.clone() };
                let line = play::episode_line(&ep);
                Nav::Replace(Box::new(Streams::new(watch, &line.replace(" · ", " • "), &line, self.play.series.clone(), sv)))
            }
        }
    }
}
