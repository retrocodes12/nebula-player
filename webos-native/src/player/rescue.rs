//! A stream that drops is picked up again instead of ending in an error. The
//! web player asks the add-ons again when a stream that was playing dies, twice
//! in five minutes (`midPlayRescue`); this goes further:
//! - the TV saying the stream failed, a DASH piece that never came, a link the
//!   download-ahead engine finds dead, or playback that stopped moving with
//!   nothing held ahead: each starts a reconnection at the same second;
//! - first the same address again (through what the engine still holds, if it
//!   holds it), then twice a fresh answer from the add-ons for the same row (its
//!   very address if still listed, else its twin from the same add-on);
//! - then, where the web player gives up with "The source did not answer with a
//!   stream" (his LG, again and again), the next best other stream of the title,
//!   from the same second: the same quality first, never a row that already
//!   failed, never in a watch party (the room plays what the host chose);
//! - while no add-on can be reached at all (the line itself is down) it keeps
//!   waiting, for up to five minutes, without spending its tries.
//! Only when every stream of the title has been tried is the error shown.
use super::{open, PlayerScreen};
use crate::addon::{self, Stream, StreamReply};
use crate::media;
use crate::play::{self, Play, Sig};
use crate::ui::Services;
use std::sync::mpsc::{channel, Receiver};

/// Playback that should move and has not for this long, with nothing held ahead by the engine, has dropped.
const STALL: f32 = 30.0;
/// A reconnection that has not started playing after this long is tried again.
const HUNG: f32 = 45.0;
/// Reconnections before the error is shown.
const MOST: u32 = 8;
/// Tries kept to the same release (the same address, then twice the add-ons' fresh answer) before another is played.
const SAME_TRIES: u32 = 3;
/// This long of good playback after a reconnection forgets the earlier ones.
const HEALTHY: f32 = 180.0;
/// While no add-on answers at all, the app keeps trying this long.
const OFFLINE_FOR: f32 = 300.0;
/// Waits before each try (seconds), by how many came before it.
const WAITS: [f32; 5] = [1.0, 2.0, 4.0, 6.0, 8.0];

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    /// A try is due at this time; true = ask the add-ons first.
    Wait(f32, bool),
    /// The add-ons are being asked: each one's rows as they come.
    Asking(Receiver<StreamReply>, Vec<(String, Vec<Stream>)>),
}

/// What a fresh answer from the add-ons offers for a dropped stream.
#[derive(Debug, PartialEq)]
pub(super) enum Choice {
    /// The same row (its very address, or its twin from the same add-on): (row, add-on).
    Same(Stream, String),
    /// Another release of the title.
    Other(Stream, String),
    Nothing,
}

/// The row to go on with. `other`: another release may be played (the same one has failed enough).
/// `order`: the add-ons in the viewer's order. `failed`: addresses that dropped already this sitting.
pub(super) fn choose(replies: &[(String, Vec<Stream>)], order: &[String], url: &str, sig: &Sig, failed: &[String], other: bool) -> Choice {
    let fresh = |u: &str| !other || !failed.iter().any(|f| f == u);
    for (name, rows) in replies {
        if let Some(r) = rows.iter().find(|r| !r.url.is_empty() && r.url == url && fresh(&r.url)) {
            return Choice::Same(r.clone(), name.clone());
        }
    }
    if let Some((name, rows)) = replies.iter().find(|(n, _)| *n == sig.addon) {
        // The same file under a fresh link (a film), else the add-on's own twin of it.
        let same = rows.iter().position(|r| !r.url.is_empty() && play::matches(r, sig) && fresh(&r.url)).or(play::twin(rows, sig).filter(|i| fresh(&rows[*i].url)));
        if let Some(i) = same {
            return Choice::Same(rows[i].clone(), name.clone());
        }
    }
    if !other {
        return Choice::Nothing;
    }
    // Another release: one with sound before a silent one, the same quality before others (higher before lower),
    // then the viewer's add-on order, then the add-on's own order.
    let want = crate::pick::rank(&sig.res) as i32;
    let mut best: Option<((bool, i32, usize, usize), &Stream, &String)> = None;
    for (name, rows) in replies {
        let group = order.iter().position(|o| o == name).unwrap_or(order.len());
        for (at, r) in rows.iter().enumerate() {
            if r.url.is_empty() || !r.link.is_empty() || r.url == url || failed.iter().any(|f| *f == r.url) {
                continue;
            }
            let rank = crate::pick::rank(crate::release::parse(&r.name, &r.title).res) as i32;
            let off = if rank == want { 0 } else if rank > want { rank - want } else { 10 + want - rank };
            let key = (crate::pick::no_sound(&r.name, &r.title, &r.file), off, group, at);
            if best.as_ref().is_none_or(|(k, _, _)| key < *k) {
                best = Some((key, r, name));
            }
        }
    }
    best.map_or(Choice::Nothing, |(_, r, name)| Choice::Other(r.clone(), name.clone()))
}

#[derive(Default)]
pub(super) struct Rescue {
    stage: Stage,
    tries: u32,
    /// When playback last moved on, and where it was then.
    moved: (f32, i64),
    /// When the last try was made, and since when no add-on could be reached.
    tried_at: f32,
    offline_since: Option<f32>,
    /// A reconnection has been made and the stream has not played since.
    pending: bool,
    /// The stream has played at some point (the second it reached is worth going back to).
    played: bool,
    /// Where the last reconnection started from: a second of playback past it means it worked.
    from_ms: i64,
    /// Where playback was when the drop was seen, and whether it was the engine finding the link dead.
    drop_at: i64,
    dead: bool,
    /// When the drop was seen.
    seen_at: f32,
    /// Addresses that dropped this sitting (never chosen again when another release is looked for).
    failed: Vec<String>,
    /// The last try went to another release.
    switched: bool,
    /// An error the TV just reported (judged after the events, see `judge`), and one reported while this stream was
    /// still loading, which counts only if it never starts.
    pub tv_error: Option<(String, f32)>,
    load_error: Option<(String, f32)>,
    /// Where the TV last said "end of stream" that was taken for a drop.
    eos_at: Option<i64>,
}

/// How long a stream that reported an error while loading has to start playing before the error counts.
const LOAD_ERROR_WAIT: f32 = 8.0;

// SOUND_WARNING: "Audio Codec Not Supported" is what the TV says about a file whose sound tracks include one it
// cannot play while it plays another (an MKV with TrueHD or DTS beside Dolby): seen at 0:00 of a film that then
// played 46 minutes. Never a drop by itself; a file that truly cannot play does not move, and the stall watch
// catches that.

impl PlayerScreen {
    /// "Reconnecting…" is on screen: not in the first 2.5 s after an error (the TV plays past some of them).
    pub(super) fn rescuing(&self, now: f32) -> bool {
        match self.rescue.stage {
            Stage::Idle => self.rescue.pending,
            Stage::Wait(..) => self.rescue.tries > 0 || now - self.rescue.seen_at >= 2.5,
            Stage::Asking(..) => true,
        }
    }

    /// What the notice says while it is.
    pub(super) fn rescue_words(&self) -> &'static str {
        if self.rescue.switching_soon() {
            "The stream dropped. Trying another source\u{2026}"
        } else {
            "The stream dropped. Reconnecting\u{2026}"
        }
    }

    /// Looks for a dropped stream and works on picking it up. True while it is busy.
    pub(super) fn tick_rescue(&mut self, sv: &Services) -> bool {
        let now = sv.now;
        self.rescue.played |= self.started;
        if self.pos_ms != self.rescue.moved.1 || self.paused || !self.started {
            self.rescue.moved = (now, self.pos_ms);
        }
        if self.started && self.rescue.pending && (self.pos_ms - self.rescue.from_ms).abs() >= 1000 {
            crate::log(&format!("rescue: playing again at {}", super::clock(self.pos_ms)));
            self.rescue.pending = false;
        }
        // Not while the error it gave up with is on screen: that forgot the giving up itself, and the whole round
        // of tries began again from that very error (at once, and for good, when the line was what had gone).
        if self.started && self.failed.is_none() && self.rescue.tries > 0 && now - self.rescue.tried_at > HEALTHY && !self.rescuing(now) {
            self.rescue.tries = 0;
        }
        match std::mem::take(&mut self.rescue.stage) {
            Stage::Idle => self.watch_for_drop(sv),
            // The TV calls some hiccups errors and plays on: then nothing is done (and no try is spent).
            Stage::Wait(_, _) if !self.rescue.dead && self.started && self.pos_ms >= self.rescue.drop_at + 1500 => {
                crate::log("rescue: the TV played on by itself");
            }
            Stage::Wait(at, fresh) if now >= at => {
                if fresh && !self.play.watch.id.is_empty() && !sv.addons.is_empty() {
                    let (tx, rx) = channel();
                    addon::fetch_streams(sv.agent.clone(), &sv.addons, &self.play.watch.kind, &self.play.watch.id, tx);
                    self.rescue.stage = Stage::Asking(rx, Vec::new());
                } else {
                    self.reconnect(None, sv);
                }
            }
            Stage::Asking(rx, mut replies) => {
                let mut done = false;
                while let Ok(reply) = rx.try_recv() {
                    match reply {
                        StreamReply::From(name, rows) => replies.push((name, rows)),
                        StreamReply::Done => done = true,
                    }
                }
                if !done {
                    self.rescue.stage = Stage::Asking(rx, replies);
                } else if replies.iter().all(|(_, rows)| rows.is_empty()) {
                    // Nobody answers: the line is down. Wait for it without spending a try, for a while.
                    let since = *self.rescue.offline_since.get_or_insert(now);
                    if now - since < OFFLINE_FOR {
                        crate::log("rescue: no add-on answers (the connection is down?), waiting for it");
                        self.rescue.stage = Stage::Wait(now + 10.0, true);
                    } else {
                        self.give_up("the connection did not come back");
                    }
                } else {
                    self.rescue.offline_since = None;
                    let order: Vec<String> = sv.addons.iter().map(|a| a.name.clone()).collect();
                    let other = self.rescue.may_switch(sv);
                    let p = &self.play;
                    let make = |row: &Stream, name: &str, res: &str| {
                        let mut np = Play::new(p.watch.clone(), &p.episode, row, name, res, p.series.clone());
                        np.title = p.title.clone();
                        np
                    };
                    match choose(&replies, &order, &p.url, &p.sig, &self.rescue.failed, other) {
                        Choice::Same(row, name) => {
                            let np = make(&row, &name, &p.sig.res);
                            self.rescue.switched = false;
                            self.reconnect(Some(np), sv);
                        }
                        Choice::Other(row, name) => {
                            let np = make(&row, &name, crate::release::parse(&row.name, &row.title).res);
                            crate::log(&format!("rescue: the same release keeps dropping, going on with another from {name} ({})", np.sig.res));
                            self.rescue.switched = true;
                            self.reconnect(Some(np), sv);
                        }
                        // Nobody lists it now: the same address once more, as the web player does; past that, nothing is left.
                        Choice::Nothing if other => self.give_up("no other stream of this title played"),
                        Choice::Nothing => self.reconnect(None, sv),
                    }
                }
            }
            other => self.rescue.stage = other,
        }
        if !matches!(self.rescue.stage, Stage::Idle) {
            // What failed keeps saying so until it is replaced (a DASH session's own status): not on screen meanwhile.
            self.failed = None;
        }
        !matches!(self.rescue.stage, Stage::Idle) || self.rescue.pending
    }

    /// Is the stream down? Then the first try is planned (and the error, if any, is not shown).
    fn watch_for_drop(&mut self, sv: &Services) {
        let now = sv.now;
        let guest = sv.party.lock().ok().is_some_and(|p| p.as_ref().is_some_and(|p| !p.host));
        if guest || self.ended || self.stand_in() || !self.play.url.starts_with("http") {
            return;
        }
        let dead = self.held.as_ref().and_then(|h| h.stats()).is_some_and(|s| s.dead);
        let stalled = self.started && !self.paused && self.held.is_none() && now - self.rescue.moved.0 > STALL;
        let hung = self.rescue.pending && !self.started && now - self.rescue.tried_at > HUNG;
        let why = match (&self.failed, dead, stalled || hung) {
            (Some(why), ..) => why.clone(),
            (None, true, _) => "the link stopped answering".to_string(),
            (None, false, true) => format!("no progress for {:.0} s", if hung { HUNG } else { STALL }),
            _ => return,
        };
        // A stream that never played gets one quiet try (a connection that dropped as it opened); one that played, more.
        let allowed = if self.played() { MOST } else { 1 };
        if self.rescue.tries >= allowed {
            return; // the error stays on screen
        }
        crate::log(&format!("rescue: the stream dropped ({why}) at {}, reconnecting (try {})", super::clock(self.pos_ms), self.rescue.tries + 1));
        if !self.rescue.failed.contains(&self.play.url) {
            self.rescue.failed.push(self.play.url.clone());
        }
        self.failed = None;
        // The first try is the same address (quick, and the engine may still hold the stream); later ones ask the add-ons.
        let fresh = dead || self.rescue.tries > 0;
        (self.rescue.drop_at, self.rescue.dead, self.rescue.seen_at) = (self.pos_ms, dead, now);
        // Never before 2.5 s: long enough to see whether the TV plays on past its own error.
        self.rescue.stage = Stage::Wait(now + WAITS[(self.rescue.tries as usize).min(WAITS.len() - 1)].max(2.5), fresh);
        if self.played() && self.player.is_ok() {
            self.save(sv);
        }
    }

    fn played(&self) -> bool {
        self.rescue.played
    }

    /// Opens the stream again from where it was: `fresh` = a new row from the add-ons, else the same address.
    fn reconnect(&mut self, fresh: Option<Play>, sv: &Services) {
        let now = sv.now;
        self.rescue.tries += 1;
        (self.rescue.tried_at, self.rescue.pending, self.rescue.moved) = (now, true, (now, self.pos_ms));
        let at = if self.live || !self.played() { self.resume_ms } else { Some(self.pos_ms.max(0)) };
        self.rescue.from_ms = at.unwrap_or(self.pos_ms);
        let screen = (sv.w as i32, sv.h as i32);
        // The TV lets go of the old stream before it is given the new one.
        self.player = Err(String::new());
        let reuse = fresh.is_none() && self.made.is_none() && self.held.as_ref().is_some_and(|h| !h.stats().is_some_and(|s| s.dead));
        if reuse {
            // The engine still holds the stream (and goes on fetching it): only the TV's side is opened again.
            crate::log("rescue: opening the held stream again");
            let url = self.held.as_ref().map(|h| h.url.clone()).unwrap_or_default();
            self.player = media::Player::open(&url, screen, at);
        } else {
            let renew = fresh.as_ref().is_some_and(|p| p.url != self.play.url);
            if let Some(p) = fresh {
                if !self.rescue.switched {
                    crate::log(&format!("rescue: {} the add-on's fresh answer", if p.url == self.play.url { "the same address in" } else { "the same release from" }));
                }
                self.play = p;
            }
            (self.made, self.held, self.relayed) = (None, None, None);
            let o = open::open(&self.play, sv, at, crate::fed::wanted());
            let fed = o.made.as_ref().is_some_and(|m| m.frames.is_some());
            (self.made, self.held, self.relayed, self.player) = (o.made, o.held, o.relayed, o.player);
            self.resume_ms = at.filter(|_| !fed);
            if renew {
                // Another file: its own tracks and chapters, and the next episode's twin, are found again for it.
                self.renew_own(sv);
                self.segments = crate::skip::Segments::default();
                let (tx, rx) = channel();
                crate::skip::fetch(sv.agent.clone(), &self.play.watch.id, tx);
                self.segments_rx = rx;
                if matches!(self.up, super::next::Up::Ready(_)) {
                    self.up = super::next::Up::Idle;
                }
            }
        }
        if reuse {
            self.resume_ms = at;
        }
        (self.started, self.failed, self.opened, self.buffering) = (false, None, None, false);
    }

    fn give_up(&mut self, why: &str) {
        crate::log(&format!("rescue: giving up ({why})"));
        (self.rescue.pending, self.rescue.offline_since) = (false, None);
        self.rescue.tries = MOST;
        // Given up is given up: the TV lets go of the stream, and nothing goes on being fetched for it (the engine's
        // lanes asked a dead line again every two seconds for as long as the error stayed on screen).
        self.player = Err(String::new());
        (self.made, self.held, self.relayed) = (None, None, None);
        self.failed = Some(format!("the stream dropped and {why}"));
    }
}

impl Rescue {
    /// Another release may be played: the same one has had its tries, and no watch party plays along.
    fn may_switch(&self, sv: &Services) -> bool {
        self.tries >= SAME_TRIES && sv.party.lock().map_or(true, |p| p.is_none())
    }

    /// The try now due will go to another release.
    fn switching_soon(&self) -> bool {
        self.switched || (self.tries >= SAME_TRIES && !matches!(self.stage, Stage::Idle))
    }
}

/// How close to a film's end the TV's "end of stream" is taken for the end.
const END_SLACK_MS: i64 = 90_000;

impl PlayerScreen {
    /// The TV says the stream ended. Near the end of a film (or of a stand-in clip) that is the end; anywhere else (a
    /// live stream, a film part-way, a length never known) a connection closed early, and the stream is picked up again
    /// like any other drop. Before, every one of these ended playback and went back to the stream list.
    /// The TV's errors and its end of stream, after the frame's events: a warning is let go; an error while the
    /// stream loads waits to see whether it starts; one while it plays is a drop (and the rescue's grace still lets the
    /// TV play on by itself). Before, every error was a drop at once, and a reconnect that loaded with the TV's sound
    /// warning counted as dropping again: the rescue went on trying and switched releases while each one played.
    pub(super) fn judge(&mut self, sv: &Services) {
        if let Some((why, at)) = self.rescue.tv_error.take() {
            if why.contains("Audio Codec Not Supported") {
                // Never a drop (see SOUND_WARNING).
            } else if !self.started {
                self.rescue.load_error = Some((why, at));
            } else {
                (self.failed, self.failed_at) = (Some(why), (sv.now, self.pos_ms));
            }
        }
        if let Some((why, at)) = self.rescue.load_error.take() {
            if !self.started && sv.now - at < LOAD_ERROR_WAIT {
                self.rescue.load_error = Some((why, at));
            } else if !self.started {
                crate::log(&format!("media: the stream did not start after \"{why}\""));
                (self.failed, self.failed_at) = (Some(why), (sv.now, self.pos_ms));
            }
        }
        self.judge_end(sv);
    }

    fn judge_end(&mut self, sv: &Services) {
        let near_end = !self.live && self.dur_ms.is_some_and(|d| d > 0 && self.pos_ms >= d - END_SLACK_MS);
        // The end again at the same place after picking it up there: the stream truly ends there (a length the
        // TV overstated, a live event that is over), not a drop to try again and again.
        let again = self.rescue.eos_at.is_some_and(|at| (self.pos_ms - at).abs() < 5_000);
        if !self.ended || near_end || self.stand_in() || again {
            return;
        }
        self.rescue.eos_at = Some(self.pos_ms);
        self.ended = false;
        crate::log(&format!("media: the TV said the stream ended at {}{}, taken for a drop", super::clock(self.pos_ms), self.dur_ms.map_or(String::new(), |d| format!(" of {}", super::clock(d)))));
        (self.failed, self.failed_at) = (Some("the stream ended early".to_string()), (sv.now, self.pos_ms));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, title: &str, url: &str, file: &str) -> Stream {
        Stream { name: name.into(), title: title.into(), url: url.into(), file: file.into(), ..Stream::default() }
    }

    #[test]
    fn a_dropped_stream_goes_on_with_itself_then_its_twin_then_the_closest_other_release() {
        let sig = Sig { addon: "A".into(), name: "4K".into(), file: "Film.2024.2160p.WEB-DL.DDP5.1.mkv".into(), binge: String::new(), res: "4K".into() };
        let order = vec!["A".to_string(), "B".to_string()];
        let replies = vec![
            ("B".to_string(), vec![row("4K", "Film.2024.2160p.BluRay.DTS-HD.MA.5.1", "https://b/dts", ""), row("4K", "Film.2024.2160p.WEB.DDP5.1", "https://b/4k", ""), row("1080p", "Film.2024.1080p", "https://b/1080", "")]),
            ("A".to_string(), vec![row("720p", "Film 720p", "https://a/720", ""), row("4K", "x", "https://a/new-link", "Film.2024.2160p.WEB-DL.DDP5.1.mkv")]),
        ];
        // The very address, when it is listed.
        let with_same = vec![("A".to_string(), vec![row("4K", "x", "https://a/old", "")])];
        assert!(matches!(choose(&with_same, &order, "https://a/old", &sig, &[], false), Choice::Same(r, _) if r.url == "https://a/old"));
        // Else the same file from the same add-on, under a fresh link.
        assert!(matches!(choose(&replies, &order, "https://a/old", &sig, &[], false), Choice::Same(r, n) if r.url == "https://a/new-link" && n == "A"));
        // The same release has had its tries and its fresh link dropped too: the closest other, with sound, same quality.
        let failed = vec!["https://a/old".to_string(), "https://a/new-link".to_string()];
        assert!(matches!(choose(&replies, &order, "https://a/new-link", &sig, &failed, true), Choice::Other(r, n) if r.url == "https://b/4k" && n == "B"));
        // Not while only the same release may play.
        assert_eq!(choose(&replies, &order, "https://a/new-link", &sig, &failed, false), Choice::Same(replies[1].1[1].clone(), "A".into()));
        // Everything tried: nothing left.
        let all: Vec<String> = ["https://a/old", "https://a/new-link", "https://a/720", "https://b/dts", "https://b/4k", "https://b/1080"].iter().map(|s| s.to_string()).collect();
        assert_eq!(choose(&replies, &order, "https://b/1080", &sig, &all, true), Choice::Nothing);
    }
}
