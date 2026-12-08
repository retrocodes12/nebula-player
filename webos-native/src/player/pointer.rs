//! The player under the remote's pointer, as the web player has it: moving
//! the pointer wakes the controls, a click on the picture pauses or plays on,
//! a click on the bar jumps there, the round buttons, the toolbar, its lists
//! and the Subtitles panel take the focus where the pointer rests.
use super::{jump, Focus, PlayerScreen};
use crate::point;
use crate::prefs;
use crate::ui::{Button, Nav, Screen, Services};

pub const VIDEO: u64 = 1;
pub const TOP: u64 = 2;
pub const JUMP: u64 = 3;
pub const PLAY: u64 = 4;
pub const SCRUB: u64 = 5;
pub const TOOL: u64 = 6;
pub const MENU: u64 = 7;
pub const SKIP: u64 = 8;
pub const UP_NEXT: u64 = 9;
pub const INFO: u64 = 10;
pub const PANEL: u64 = 11;
/// A place in the reactions picker: `row * 16 + col`.
pub const REACT: u64 = 12;
/// A row of the watch party's panel (0 = Write a message, then the others in it).
pub const PARTY: u64 = 13;

/// A spot in 1080p units.
pub fn spot(s: f32, x: f32, y: f32, w: f32, h: f32, zone: u64, n: usize) {
    point::spot(x * s, y * s, w * s, h * s, point::id(zone, n as u64));
}

/// A round button's spot.
pub fn round(s: f32, cx: f32, cy: f32, d: f32, zone: u64, n: usize) {
    spot(s, cx - d / 2.0, cy - d / 2.0, d, d, zone, n);
}

impl PlayerScreen {
    /// The pointer moved: the controls come up (and stay while it moves). True when they were down.
    pub(super) fn pointer_moved(&mut self, sv: &Services) -> bool {
        let was = self.controls_shown(sv.now);
        self.chrome_until = sv.now + prefs::controls_hide(&sv.prefs);
        !was
    }

    pub(super) fn point_at(&mut self, id: u64, _sv: &Services) -> bool {
        let n = point::n(id) as usize;
        let before = (self.focus, self.menu);
        if self.party_panel.is_some() {
            return self.party_panel_point(id);
        }
        match point::zone(id) {
            REACT if self.react.picker.is_some() => return self.react_point(n),
            _ if self.react.picker.is_some() => return false,
            PANEL => return self.panel_point(n),
            TOP => self.focus = Focus::Top(n.min(1)),
            TOOL if n < self.tools().len() => {
                if self.menu.is_some_and(|(tool, _)| Some(&tool) != self.tools().get(n)) {
                    self.menu = None;
                }
                self.focus = Focus::Tool(n);
            }
            MENU => {
                if let Some((tool, _)) = self.menu {
                    if n < self.rows(tool).len() {
                        self.menu = Some((tool, n));
                    }
                }
            }
            INFO | VIDEO => {}
            _ if self.menu.is_none() => self.focus = Focus::Idle,
            _ => {}
        }
        before != (self.focus, self.menu)
    }

    pub(super) fn click_at(&mut self, id: Option<u64>, sv: &Services) -> Nav {
        let Some(id) = id else { return Nav::Stay };
        let n = point::n(id) as usize;
        let zone = point::zone(id);
        // The party's panel: a click on one of its rows, keys or question is OK there; beside it, it closes.
        if self.party_panel.is_some() {
            let ours = zone == PARTY || zone == crate::sheet::ZONE || crate::keys::Keyboard::owns(id);
            if ours {
                self.point_at(id, sv);
                return self.key(Button::Ok, sv);
            }
            self.party_panel = None;
            return Nav::Stay;
        }
        // The reactions picker: a click on it is OK there, a click beside it puts it away.
        if self.react.picker.is_some() {
            if zone == REACT {
                self.point_at(id, sv);
                return self.key(Button::Ok, sv);
            }
            self.react.picker = None;
            return Nav::Stay;
        }
        // A click beside an open list puts it away first, as Back would.
        if self.menu.is_some() && !matches!(zone, MENU | TOOL) {
            self.menu = None;
            if zone == VIDEO {
                return Nav::Stay;
            }
        }
        self.chrome_until = sv.now + prefs::controls_hide(&sv.prefs);
        match zone {
            PANEL | TOOL | MENU | INFO | UP_NEXT | SKIP => {
                self.point_at(id, sv);
                if matches!(zone, UP_NEXT | SKIP) {
                    self.focus = Focus::Idle;
                }
                self.key(Button::Ok, sv)
            }
            TOP if n == 0 => {
                self.focus = Focus::Idle;
                self.key(Button::Back, sv)
            }
            TOP => {
                self.focus = Focus::Idle;
                self.info = true;
                Nav::Stay
            }
            JUMP if self.can_jump() => {
                let step = prefs::seek_step(&sv.prefs) * 1000;
                let from = self.scrub.take().map_or(self.live_ms(sv.now), |(to, _)| to);
                self.seek(jump(from, if n == 1 { step } else { -step }, self.dur_ms), sv.now);
                Nav::Stay
            }
            SCRUB if self.can_jump() && !self.live => {
                if let (Some(dur), Some(f)) = (self.dur_ms.filter(|d| *d > 0), point::along(id)) {
                    self.scrub = None;
                    // Like a press, never into the last five seconds (that would end the film).
                    self.seek(jump((dur as f64 * f as f64) as i64, 0, Some(dur)), sv.now);
                }
                Nav::Stay
            }
            PLAY | VIDEO if self.started => {
                self.focus = Focus::Idle;
                self.scrub = None;
                self.toggle_pause(sv);
                Nav::Stay
            }
            _ => Nav::Stay,
        }
    }
}
