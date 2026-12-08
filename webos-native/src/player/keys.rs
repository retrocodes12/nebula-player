//! The remote in the player: playback itself, the top row, the toolbar and its lists.
use super::{jump, panel, Focus, PlayerScreen, Tool};
use crate::prefs;
use crate::ui::{Button, Nav, Services};

impl PlayerScreen {
    /// Pause, or play on.
    pub(super) fn toggle_pause(&mut self, sv: &Services) {
        self.paused = !self.paused;
        (self.pos_ms, self.pos_at) = (self.live_ms(sv.now), sv.now);
        if let Ok(p) = &mut self.player {
            if self.paused {
                p.pause();
            } else {
                p.play();
            }
        }
        if self.paused {
            self.save(sv);
        }
    }

    /// The viewer may jump in this stream (a joined one is one endless file to the TV, a live one has no other place).
    pub(super) fn can_jump(&self) -> bool {
        self.started && !(self.made.is_some() && (!self.fed() || self.live))
    }

    fn idle_key(&mut self, b: Button, sv: &Services) -> Nav {
        let step = prefs::seek_step(&sv.prefs) * 1000;
        match b {
            Button::Back | Button::Exit => {
                self.save(sv);
                return Nav::Pop;
            }
            Button::Ok if self.scrub.is_some() => {
                if let Some((to, _)) = self.scrub.take() {
                    self.seek(to, sv.now);
                }
            }
            // Only the host controls playback: a guest's presses would be put back by the party at once.
            Button::Ok | Button::Left | Button::Right if self.party_locked && self.started => {
                self.subs.note = ("Only the host controls playback in this watch party.".into(), sv.now + 3.0);
            }
            Button::Ok if self.started => {
                // An intro or recap on screen: OK skips it, as the pill says.
                if let Some((_, end)) = self.skip_offer(sv) {
                    self.seek((end * 1000.0) as i64, sv.now);
                    return Nav::Stay;
                }
                self.toggle_pause(sv);
            }
            // A joined stream is read by the TV as one endless file, and a live one has no other place: nowhere to jump.
            Button::Right | Button::Left if self.made.is_some() && (!self.fed() || self.live) => {}
            Button::Right | Button::Left if self.started => {
                let from = self.scrub.map_or(self.live_ms(sv.now), |(to, _)| to);
                self.scrub = Some((jump(from, if b == Button::Right { step } else { -step }, self.dur_ms), sv.now));
            }
            Button::Down => self.focus = Focus::Tool(0),
            Button::Up => self.focus = Focus::Top(1),
            _ => {}
        }
        Nav::Stay
    }

    /// A press of the remote: to the open panel, card, list or tool first, else to playback itself.
    pub(super) fn press(&mut self, b: Button, sv: &Services) -> Nav {
        self.chrome_until = sv.now + prefs::controls_hide(&sv.prefs);
        if self.react.picker.is_some() {
            self.react_key(b, sv);
            return Nav::Stay;
        }
        if self.party_panel.is_some() {
            self.party_panel_key(b, sv);
            return Nav::Stay;
        }
        if self.panel.is_some() {
            self.panel_key(b, sv);
            return Nav::Stay;
        }
        if self.info {
            self.info = false;
            return Nav::Stay;
        }
        let tools = self.tools();
        if let Some((tool, row)) = self.menu {
            let n = self.rows(tool).len();
            match b {
                Button::Up if row > 0 => self.menu = Some((tool, row - 1)),
                Button::Down if row + 1 < n => self.menu = Some((tool, row + 1)),
                Button::Ok => {
                    self.choose(tool, row, sv);
                    self.menu = None;
                }
                Button::Back | Button::Exit | Button::Left | Button::Right => self.menu = None,
                _ => {}
            }
            return Nav::Stay;
        }
        // The next episode's card takes OK and Back while it is up.
        if self.offered.is_some() && self.focus == Focus::Idle {
            match b {
                Button::Ok => {
                    self.go_now = true;
                    return Nav::Stay;
                }
                Button::Back | Button::Exit => {
                    (self.offered, self.counting, self.dismissed) = (None, None, true);
                    return Nav::Stay;
                }
                _ => {}
            }
        }
        match self.focus {
            Focus::Idle => return self.idle_key(b, sv),
            Focus::Top(at) => match b {
                Button::Left if at > 0 => self.focus = Focus::Top(0),
                Button::Right if at == 0 => self.focus = Focus::Top(1),
                Button::Down | Button::Back | Button::Exit => self.focus = Focus::Idle,
                Button::Ok if at == 0 => {
                    self.save(sv);
                    return Nav::Pop;
                }
                Button::Ok => self.info = true,
                _ => {}
            },
            Focus::Tool(at) => match b {
                Button::Left if at > 0 => self.focus = Focus::Tool(at - 1),
                Button::Right if at + 1 < tools.len() => self.focus = Focus::Tool(at + 1),
                Button::Up | Button::Back | Button::Exit => self.focus = Focus::Idle,
                Button::Ok => match tools.get(at) {
                    Some(Tool::Subtitles) => self.panel = Some(panel::Panel::open(self)),
                    Some(Tool::Next) => {
                        (self.go_now, self.dismissed, self.focus) = (true, false, Focus::Idle);
                        self.offered.get_or_insert(sv.now);
                    }
                    Some(tool) => self.menu = Some((*tool, self.current(*tool))),
                    None => {}
                },
                _ => {}
            },
        }
        Nav::Stay
    }
}
