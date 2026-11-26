//! The add-ons page under the remote's pointer: each button takes the focus
//! where the pointer rests (the list does not scroll under it), a click does
//! what OK does there; Replace and Cancel answer the question Configure asks.
use super::{Addons, Mode};
use crate::ui::{Button, Nav, Screen, Services};

pub const ROW: u64 = 1;
pub const CONFIRM: u64 = 2;
/// A row that is not focused: pointing at it (or clicking it) only brings the remote there.
pub const BODY: u64 = 3;

impl Addons {
    pub(super) fn point_at(&mut self, id: u64) -> bool {
        match &mut self.mode {
            Mode::Type { keys, .. } => keys.point(id),
            Mode::List if crate::point::zone(id) == BODY => {
                let row = crate::point::n(id) as usize;
                if row == 0 || row > self.entries.len() || row == self.row {
                    return false;
                }
                (self.row, self.col, self.held) = (row, 0, true);
                true
            }
            Mode::List if crate::point::zone(id) == ROW => {
                let (row, col) = crate::point::unpair(crate::point::n(id));
                let cols = match self.entries.get(row.wrapping_sub(1)) {
                    _ if row == 0 => super::TOP.len() + 1,
                    Some(e) if self.configurable.contains(&e.url) => 5,
                    _ => 4,
                };
                if row > self.entries.len() || col >= cols || (row, col) == (self.row, self.col) {
                    return false;
                }
                (self.row, self.col, self.held) = (row, col, true);
                true
            }
            _ => false,
        }
    }

    pub(super) fn click_at(&mut self, id: Option<u64>, sv: &Services) -> Nav {
        let Some(id) = id else { return Nav::Stay };
        if matches!(self.mode, Mode::Confirm { .. }) && crate::point::zone(id) == CONFIRM {
            return self.key(if crate::point::n(id) == 0 { Button::Ok } else { Button::Back }, sv);
        }
        if crate::point::zone(id) == BODY {
            self.point_at(id);
            return Nav::Stay; // a click on a row only focuses it: its actions are pressed on their own
        }
        self.point_at(id);
        let held = self.held;
        let nav = self.key(Button::Ok, sv);
        self.held = held;
        nav
    }
}
