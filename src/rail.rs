//! The rail on the left: Home, Search, Discover, My List, Guide, Add-ons, Settings. It opens,
//! with names beside the icons, when the focus moves onto it.
use crate::icons;
use crate::render::{alpha, Color, Renderer, WHITE};
use crate::text::{Text, MEDIUM};
use crate::ui::{ease_unit, px, Button};

pub const NAMES: [&str; 7] = ["Home", "Search", "Discover", "My List", "Guide", "Add-ons", "Settings"];

pub enum RailMove {
    Stay,
    /// The focus goes back to the page.
    Leave,
    Open(usize),
}

#[derive(Default)]
pub struct Rail {
    pub focus: Option<usize>,
    open: f32,
}

impl Rail {
    pub fn key(&mut self, b: Button) -> RailMove {
        let Some(at) = self.focus else { return RailMove::Stay };
        match b {
            Button::Up if at > 0 => self.focus = Some(at - 1),
            Button::Down if at + 1 < NAMES.len() => self.focus = Some(at + 1),
            Button::Right | Button::Back => {
                self.focus = None;
                return RailMove::Leave;
            }
            Button::Ok => {
                self.focus = None;
                return if at == 0 { RailMove::Leave } else { RailMove::Open(at) };
            }
            _ => {}
        }
        RailMove::Stay
    }

    /// How wide the rail is drawn now (1080p units): it opens with names beside the icons.
    pub fn width(&self) -> f32 {
        80.0 + 200.0 * self.open
    }

    pub fn update(&mut self, dt: f32) -> bool {
        ease_unit(&mut self.open, if self.focus.is_some() { 1.0 } else { 0.0 }, 16.0, dt)
    }

    /// Draws the rail over the page. `here` = the page the viewer is on.
    pub fn draw(&self, r: &mut Renderer, t: &mut Text, s: f32, here: usize) {
        let w = self.width();
        // Closed, the icons stand on Home's own charcoal (rows slide away under it); open, a panel.
        let ground: Color = [13, 13, 13, 255];
        // Open, the page behind steps back and the panel's edge melts into it over a wide band (it cut the page's
        // words off at a hard line before), the panel's colour coming in as it opens rather than at once.
        if self.open > 0.0 {
            r.fill(w * s, 0.0, (1920.0 - w) * s, 1080.0 * s, [0, 0, 0, (110.0 * self.open) as u8]);
        }
        let panel = mix(ground, [11, 11, 15, 255], self.open);
        r.fill(0.0, 0.0, w * s, 1080.0 * s, panel);
        let edge = 48.0 + 132.0 * self.open;
        r.gradient(w * s - 1.0, 0.0, edge * s, 1080.0 * s, [alpha(panel, 0.92), alpha(panel, 0.0), alpha(panel, 0.0), alpha(panel, 0.92)]);
        for (i, icon) in icons::RAIL.iter().enumerate() {
            let y = 400.0 + 70.0 * i as f32;
            let lit = self.focus == Some(i);
            if lit {
                r.rrect(14.0 * s, (y - 28.0) * s, (w - 28.0) * s, 56.0 * s, 14.0 * s, [255, 255, 255, 30]);
            }
            let c: Color = if lit || (self.focus.is_none() && i == here) { WHITE } else { [150, 150, 158, 255] };
            icons::draw(r, icon, 40.0 * s, y * s, 1.25 * s, c);
            if self.open > 0.05 {
                t.draw(r, MEDIUM, px(20.0, s), 84.0 * s, (y + 7.0) * s, NAMES[i], alpha(c, self.open));
            }
        }
    }
}

/// `a` to `b` by `k` (0 to 1).
fn mix(a: Color, b: Color, k: f32) -> Color {
    let k = k.clamp(0.0, 1.0);
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * k).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rail_moves_opens_and_gives_the_focus_back() {
        let mut rail = Rail { focus: Some(0), open: 0.0 };
        assert!(matches!(rail.key(Button::Up), RailMove::Stay));
        assert_eq!(rail.focus, Some(0));
        rail.key(Button::Down);
        assert_eq!(rail.focus, Some(1));
        assert!(matches!(rail.key(Button::Ok), RailMove::Open(1)));
        assert_eq!(rail.focus, None);
        // The last entry (Settings) stays put going down.
        rail.focus = Some(6);
        rail.key(Button::Down);
        assert_eq!(rail.focus, Some(6));
        assert_eq!(NAMES[2], "Discover");
        assert!(matches!(rail.key(Button::Right), RailMove::Leave));
        rail.focus = Some(0);
        assert!(matches!(rail.key(Button::Ok), RailMove::Leave));
    }
}
