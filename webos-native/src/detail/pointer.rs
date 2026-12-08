//! The title page under the remote's pointer: the buttons, the cast, the
//! seasons and the episodes take the focus where it rests, without the page
//! scrolling under it; the round back button closes the page.
use super::{Detail, Zone};
use crate::ui::{Button, Nav, Screen, Services};

pub const BACK: u64 = 1;
pub const BUTTON: u64 = 2;
pub const CAST: u64 = 3;
pub const SEASON: u64 = 4;
pub const EPISODE: u64 = 5;
pub const STAR: u64 = 6;

/// A spot in 1080p units.
pub fn spot(s: f32, x: f32, y: f32, w: f32, h: f32, zone: u64, n: usize) {
    crate::point::spot(x * s, y * s, w * s, h * s, crate::point::id(zone, n as u64));
}

impl Detail {
    pub(super) fn point_at(&mut self, id: u64) -> bool {
        if self.trailer.is_some() {
            return false;
        }
        let n = crate::point::n(id) as usize;
        let (zone, season, episode) = (self.zone, self.season, self.episode);
        match crate::point::zone(id) {
            BACK => self.zone = Zone::Back,
            BUTTON if n < self.buttons().len() => self.zone = Zone::Buttons(n),
            STAR if n < 5 => self.zone = Zone::Stars(n),
            CAST if n < self.cast().len() => self.zone = Zone::Cast(n),
            EPISODE if n < self.shown().len() => (self.zone, self.episode) = (Zone::Episodes, n),
            _ => {}
        }
        (zone, season, episode) != (self.zone, self.season, self.episode)
    }

    pub(super) fn click_at(&mut self, id: Option<u64>, sv: &Services) -> Nav {
        // The trailer's panel closes with a click anywhere, as with OK.
        if self.trailer.is_some() {
            return self.key(Button::Ok, sv);
        }
        let Some(id) = id else { return Nav::Stay };
        match crate::point::zone(id) {
            BACK => Nav::Pop,
            // A season is chosen by a click (pointing on the way to the episodes must not change it).
            SEASON => {
                let n = crate::point::n(id) as usize;
                if n < self.seasons.len() {
                    (self.zone, self.season) = (Zone::Seasons, n);
                }
                Nav::Stay
            }
            _ => {
                self.point_at(id);
                self.key(Button::Ok, sv)
            }
        }
    }
}
