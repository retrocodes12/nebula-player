//! Home under the remote's pointer: a card, the carousel's buttons or an entry
//! of the rail takes the focus where the pointer rests (the page does not
//! scroll under it), a click does what OK does there, "See all" opens the row.
use super::*;

pub const CARD: u64 = 1;
pub const MORE: u64 = 2;
pub const HERO: u64 = 3;
pub const RAIL: u64 = 4;

/// The rail covers the cards under it; each entry is a spot.
pub fn rail_spots(rail: &Rail, s: f32) {
    let w = rail.width();
    crate::point::cover(0.0, 0.0, (w + 20.0) * s, 1080.0 * s);
    for i in 0..crate::rail::NAMES.len() {
        let y = 400.0 + 70.0 * i as f32;
        crate::point::spot(0.0, (y - 35.0) * s, w * s, 70.0 * s, crate::point::id(RAIL, i as u64));
    }
}

impl Home {
    pub(super) fn point_at(&mut self, id: u64) -> bool {
        let n = crate::point::n(id);
        match crate::point::zone(id) {
            RAIL => {
                let at = Some(n as usize);
                if n as usize >= crate::rail::NAMES.len() || self.rail.focus == at {
                    return false;
                }
                self.rail.focus = at;
            }
            HERO => {
                if self.feat.button.is_none() && !self.featured_enter() {
                    return false;
                }
                let at = Some(n.min(1) as usize);
                if self.feat.button == at && self.rail.focus.is_none() {
                    return false;
                }
                (self.feat.button, self.rail.focus) = (at, None);
            }
            CARD => {
                let (ri, col) = crate::point::unpair(n);
                if self.rows.get(ri).is_none_or(|r| col >= r.cards.len()) {
                    return false;
                }
                let here = self.rail.focus.is_none() && self.feat.button.is_none() && self.focus_row == ri && self.rows[ri].focus == col;
                if here {
                    return false;
                }
                if self.feat.button.take().is_some() {
                    self.hero.shown = None; // the hero follows the card again
                }
                self.rail.focus = None;
                (self.focus_row, self.rows[ri].focus) = (ri, col);
                self.mark_focus();
            }
            _ => return false,
        }
        self.touched = true;
        self.busy = true;
        true
    }

    pub(super) fn click_at(&mut self, id: Option<u64>, sv: &Services) -> Nav {
        let Some(id) = id else { return Nav::Stay };
        if crate::point::zone(id) == MORE {
            let Some(row) = self.rows.get(crate::point::n(id) as usize) else { return Nav::Stay };
            let Some(more) = row.more.clone() else { return Nav::Stay };
            return Nav::Push(Box::new(crate::catalog::Catalog::new(&row.title, more, sv)));
        }
        self.point_at(id);
        self.press(Button::Ok, sv)
    }
}
