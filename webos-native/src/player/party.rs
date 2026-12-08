//! The watch party in the player: the Party tool starts one around what plays
//! (when it can be shared) or shows the code and lets the viewer leave; the
//! party's play, pause and place are followed, and this TV's own presses are
//! said to the others.
use super::PlayerScreen;
use crate::party::{self, Event, Party};
use crate::ui::{Nav, Services};

/// Settings › Share my stream (on unless switched off).
fn share(sv: &Services) -> bool {
    crate::prefs::get(&sv.prefs, "partyShare") != serde_json::Value::Bool(false)
}

impl PlayerScreen {
    /// The Party tool's rows.
    pub(super) fn party_rows(&self, sv: &Services) -> Vec<String> {
        match sv.party.lock().ok().and_then(|p| p.as_ref().map(|p| (p.code.clone(), p.count))) {
            Some((code, n)) if !code.is_empty() => vec![format!("Code {code} \u{b7} {n} watching"), "Reactions".into(), "Leave the party".into()],
            Some(_) => vec!["Starting the party\u{2026}".into()],
            None if party::describe(&self.play, true).is_some() => vec!["Start a watch party".into()],
            None => vec!["A watch party needs a stream everyone can open".into()],
        }
    }

    pub(super) fn party_choose(&mut self, row: usize, sv: &Services) {
        let Ok(mut slot) = sv.party.lock() else { return };
        match slot.as_mut() {
            Some(p) if !p.code.is_empty() && row == 1 => {
                let _ = p;
                drop(slot);
                self.react_open();
            }
            Some(p) if !p.code.is_empty() && row == 2 => {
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
        let mut nav = Nav::Stay;
        for e in events {
            match e {
                Event::In(code, host) => self.subs.note = (if host { format!("Watch party {code}: share the code") } else { format!("You joined watch party {code}") }, sv.now + 6.0),
                Event::Notice(n) | Event::Ended(n) => self.subs.note = (n, sv.now + 4.0),
                Event::Members(_) => {}
                Event::React(emoji, name) => self.react.rise(&emoji, if name.is_empty() { "Guest" } else { &name }, sv.now),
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
        }
        nav
    }
}
