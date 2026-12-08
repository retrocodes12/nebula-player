//! The watch party in the player: the Party tool starts one around what plays
//! (when it can be shared) or shows the code and lets the viewer leave; the
//! party's play, pause and place are followed, and this TV's own presses are
//! said to the others.
use super::PlayerScreen;
use crate::party::{self, Event, Party};
use crate::ui::{Nav, Services};

/// The Party tool's rows while in a party.
const MEMBERS: &str = "Members and chat";
const REACTIONS: &str = "Reactions";
const ONLY_ON: &str = "Only I control playback: On";
const ONLY_OFF: &str = "Only I control playback: Off";
const END_ALL: &str = "End the party for everyone";
const LEAVE: &str = "Leave the party";

/// Settings › Share my stream (on unless switched off).
fn share(sv: &Services) -> bool {
    crate::prefs::get(&sv.prefs, "partyShare") != serde_json::Value::Bool(false)
}

impl PlayerScreen {
    /// The Party tool's rows.
    pub(super) fn party_rows(&self, sv: &Services) -> Vec<String> {
        match sv.party.lock().ok().and_then(|p| p.as_ref().map(|p| (p.code.clone(), p.count, p.host, p.host_only))) {
            Some((code, n, host, only)) if !code.is_empty() => {
                let mut rows = vec![format!("Code {code} \u{b7} {n} watching"), MEMBERS.into(), REACTIONS.into()];
                if host {
                    rows.push(if only { ONLY_ON } else { ONLY_OFF }.into());
                    rows.push(END_ALL.into());
                }
                rows.push(LEAVE.into());
                rows
            }
            Some(_) => vec!["Starting the party\u{2026}".into()],
            None if party::describe(&self.play, true).is_some() => vec!["Start a watch party".into()],
            None => vec!["A watch party needs a stream everyone can open".into()],
        }
    }

    pub(super) fn party_choose(&mut self, row: usize, sv: &Services) {
        let picked = self.party_rows(sv).get(row).cloned().unwrap_or_default();
        match picked.as_str() {
            REACTIONS => return self.react_open(),
            MEMBERS => return self.party_panel_open(),
            ONLY_ON | ONLY_OFF => {
                if let Some(p) = sv.party.lock().ok().as_mut().and_then(|g| g.as_mut()) {
                    p.set_host_only(picked == ONLY_OFF);
                }
                return;
            }
            END_ALL => {
                if let Ok(mut slot) = sv.party.lock() {
                    if let Some(p) = slot.as_mut() {
                        p.end_all();
                    }
                    *slot = None;
                }
                self.subs.note = ("You ended the watch party for everyone.".into(), sv.now + 4.0);
                return;
            }
            _ => {}
        }
        if row == 0 && picked.starts_with("Code ") {
            return self.party_panel_open();
        }
        let Ok(mut slot) = sv.party.lock() else { return };
        match slot.as_mut() {
            Some(p) if !p.code.is_empty() && picked == LEAVE => {
                p.leave();
                *slot = None;
                self.subs.note = ("You left the watch party.".into(), sv.now + 4.0);
            }
            Some(_) => {}
            None => {
                let Some(desc) = party::describe(&self.play, share(sv)) else { return };
                let name = crate::account::load_creds().map(|c| c.name).filter(|n| !n.is_empty()).unwrap_or("Host".into());
                *slot = Party::create(&sv.agent, &name, desc);
                if slot.is_none() {
                    self.subs.note = ("Watch party is not available in this run.".into(), sv.now + 4.0);
                }
            }
        }
    }

    /// This TV's own press (play, pause, a jump): said to the party.
    pub(super) fn party_say(&mut self, sv: &Services) {
        let pos = self.live_ms(sv.now) as f64 / 1000.0;
        if let Some(p) = sv.party.lock().ok().as_mut().and_then(|g| g.as_mut()) {
            // A guest that has not taken the party's place yet says nothing (its own resume point is not the party's).
            if p.host || self.party_synced {
                p.say(!self.paused, pos, self.live, false);
            }
        }
    }

    /// What the party said since the last frame: followed here. A switch of stream opens the new one.
    pub(super) fn tick_party(&mut self, sv: &Services) -> Nav {
        let Ok(mut slot) = sv.party.lock() else { return Nav::Stay };
        let Some(p) = slot.as_mut() else { return Nav::Stay };
        let mut events = p.poll();
        // A guest's first frames playing: the party's place as the relay last told it (the join's own state).
        if !p.host && !self.party_synced && self.started && !p.code.is_empty() && !events.iter().any(|e| matches!(e, Event::Moved(_))) {
            events.push(Event::Moved(p.state.clone()));
        }
        let (now, beat) = (p.now(), p.beat_due() && self.started);
        if beat {
            let pos = self.live_ms(sv.now) as f64 / 1000.0;
            p.say(!self.paused, pos, self.live, true);
        }
        let over = p.over;
        // A guest has no Next and skips for nobody; with Only I control on, a guest's presses don't steer either.
        (self.party_guest, self.party_locked) = (!p.host && !p.code.is_empty(), !p.host && !p.code.is_empty() && p.host_only);
        // What this TV is doing, for the others' member list.
        p.status(if !self.started { "loading" } else if self.buffering { "buffering" } else { "ready" });
        let mut nav = Nav::Stay;
        for e in events {
            match e {
                Event::In(code, host) => self.subs.note = (if host { format!("Watch party {code}: share the code") } else { format!("You joined watch party {code}") }, sv.now + 6.0),
                Event::Notice(n) | Event::Ended(n) => self.subs.note = (n, sv.now + 4.0),
                Event::Members(_) => {}
                Event::React(emoji, name) => self.react.rise(&emoji, if name.is_empty() { "Guest" } else { &name }, sv.now),
                Event::Chat(name, text) => self.party_feed_add(&name, &text, sv.now),
                Event::Moved(s) => {
                    // The party's place, as of now on the relay's clock: a jump when this TV is off by more than a moment.
                    let want = s.expect(now);
                    let here = self.live_ms(sv.now) as f64 / 1000.0;
                    if !s.live && (want - here).abs() > party::SEEK {
                        self.seek((want * 1000.0) as i64, sv.now);
                    }
                    if let Ok(pl) = &mut self.player {
                        match (s.playing, self.paused) {
                            (true, true) => pl.play(),
                            (false, false) => pl.pause(),
                            _ => {}
                        }
                    }
                    self.paused = !s.playing;
                    // What the party asked for is not said back to it.
                    (self.said, self.party_synced) = ((self.paused, self.jumps), true);
                }
                Event::Stream(d) => {
                    if let Some(play) = party::play_of(&d).filter(|pl| pl.url != self.play.url) {
                        nav = Nav::Replace(Box::new(PlayerScreen::new(play, sv)));
                    }
                }
            }
        }
        if over {
            *slot = None;
            (self.party_guest, self.party_locked, self.party_panel) = (false, false, None);
        }
        nav
    }
}
