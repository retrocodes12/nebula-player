//! The rail on the left, as the og has it on a TV (`html.tv #rail`): who is watching at the top, then
//! Home, Guide (only while an add-on has a schedule), Search, Library, Add-ons and Settings. Closed it is
//! 80 px of icons over the page, the page's own entry white and the rest grey; when the focus moves onto
//! it, it opens to 264 px with the names beside the icons, over a dimmed page.
use crate::render::{alpha, Color, Renderer, BLACK, WHITE};
use crate::text::{Text, BOLD, SEMIBOLD};
use crate::theme;
use crate::ui::{ease_unit, px, Button};
use crate::vicon;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Entry {
    Who,
    Home,
    Guide,
    Search,
    Library,
    Addons,
    Settings,
}

impl Entry {
    pub fn name(self) -> &'static str {
        match self {
            Entry::Who => "",
            Entry::Home => "Home",
            Entry::Guide => "Guide",
            Entry::Search => "Search",
            Entry::Library => "Library",
            Entry::Addons => "Add-ons",
            Entry::Settings => "Settings",
        }
    }

    fn icon(self) -> Option<&'static vicon::Icon> {
        Some(match self {
            Entry::Who => return None,
            Entry::Home => &vicon::HOME,
            Entry::Guide => &vicon::GUIDE,
            Entry::Search => &vicon::SEARCH,
            Entry::Library => &vicon::LIBRARY,
            Entry::Addons => &vicon::ADDONS,
            Entry::Settings => &vicon::SETTINGS,
        })
    }
}

/// Whether a page shows the rail, and which entry it lights.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    /// No rail (the player, a full-screen sheet).
    None,
    /// The rail, this entry lit.
    Here(Entry),
    /// The rail, lit for the page this one was opened from (a title page, its streams).
    Inherit,
}

pub enum RailMove {
    Stay,
    /// The focus goes back to the page.
    Leave,
    Open(Entry),
}

/// The profile shown at the rail's top: its name, its colour, its picture (a texture made by the app) or initial.
#[derive(Clone, Default)]
pub struct Me {
    pub name: String,
    pub color: Color,
    pub face: u32,
}

/// The closed and open widths and each entry's place (`html.tv .navitem`: 60 px tall, 10 apart; the profile 30 more).
const SHUT: f32 = 80.0;
const OPEN: f32 = 264.0;
const ITEM: f32 = 60.0;
const PITCH: f32 = 70.0;

#[derive(Default)]
pub struct Rail {
    pub focus: Option<usize>,
    open: f32,
    /// An add-on has a schedule: Guide is on the rail.
    pub guide: bool,
}

impl Rail {
    pub fn entries(&self) -> Vec<Entry> {
        let mut v = vec![Entry::Who, Entry::Home];
        if self.guide {
            v.push(Entry::Guide);
        }
        v.extend([Entry::Search, Entry::Library, Entry::Addons, Entry::Settings]);
        v
    }

    /// The focus comes onto the rail, on the page's own entry.
    pub fn enter(&mut self, lit: Entry) {
        let list = self.entries();
        self.focus = Some(list.iter().position(|e| *e == lit).unwrap_or(1));
    }

    pub fn key(&mut self, b: Button) -> RailMove {
        let Some(at) = self.focus else { return RailMove::Stay };
        let list = self.entries();
        match b {
            Button::Up if at > 0 => self.focus = Some(at - 1),
            Button::Down if at + 1 < list.len() => self.focus = Some(at + 1),
            Button::Right | Button::Back => {
                self.focus = None;
                return RailMove::Leave;
            }
            Button::Ok => {
                self.focus = None;
                return RailMove::Open(list[at.min(list.len() - 1)]);
            }
            _ => {}
        }
        RailMove::Stay
    }

    /// How wide the rail is drawn now (1080p units).
    pub fn width(&self) -> f32 {
        SHUT + (OPEN - SHUT) * self.open
    }

    pub fn update(&mut self, dt: f32) -> bool {
        ease_unit(&mut self.open, if self.focus.is_some() { 1.0 } else { 0.0 }, 16.0, dt)
    }

    /// Entry `i`'s top edge.
    fn top(&self, i: usize, n: usize) -> f32 {
        // The column is centred: every entry 60 + 10 under it, the profile's 30 instead of 10.
        let h = n as f32 * PITCH + 20.0;
        let y0 = 540.0 - h / 2.0;
        y0 + if i > 0 { ITEM + 30.0 + (i - 1) as f32 * PITCH } else { 0.0 }
    }

    /// Draws the rail over the page. `lit` = the page's own entry. Each entry is a pointer spot in `zone`.
    pub fn draw(&self, r: &mut Renderer, t: &mut Text, s: f32, lit: Entry, me: &Me, zone: u64) {
        let w = self.width();
        let k = self.open;
        if k > 0.0 {
            // The page steps back (`#railScrim`), the panel's shadow falls on it, the panel itself.
            r.fill(0.0, 0.0, 1920.0 * s, 1080.0 * s, [0, 0, 0, (158.0 * k) as u8]);
            let edge = 130.0;
            let clear = [0, 0, 0, 0];
            let shade = [0, 0, 0, (140.0 * k) as u8];
            r.gradient(w * s, 0.0, edge * s, 1080.0 * s, [shade, clear, clear, shade]);
            r.fill(0.0, 0.0, w * s, 1080.0 * s, [11, 11, 15, (245.0 * k) as u8]);
        }
        let list = self.entries();
        let pad = 10.0 + 6.0 * k;
        let iw = w - 2.0 * pad;
        crate::point::cover(0.0, 0.0, (w + 10.0) * s, 1080.0 * s);
        for (i, e) in list.iter().enumerate() {
            let y = self.top(i, list.len());
            let focused = self.focus == Some(i);
            crate::point::spot(0.0, (y - 5.0) * s, w * s, PITCH * s, crate::point::id(zone, i as u64));
            if focused {
                r.rrect(pad * s, y * s, iw * s, ITEM * s, 16.0 * s, [255, 255, 255, 41]);
                r.ring((pad - 3.0) * s, (y - 3.0) * s, (iw + 6.0) * s, (ITEM + 6.0) * s, 19.0 * s, 3.0 * s, WHITE);
            } else if *e == lit && k > 0.0 {
                r.rrect(pad * s, y * s, iw * s, ITEM * s, 16.0 * s, [255, 255, 255, (26.0 * k) as u8]);
            }
            let ink: Color = if focused || *e == lit { WHITE } else { theme::INK2 };
            let (cx, cy) = (pad + 15.0 + 15.0, y + ITEM / 2.0);
            match e.icon() {
                Some(icon) => vicon::draw(r, icon, cx * s, cy * s, 30.0 * s, ink),
                None => avatar(r, t, s, cx, cy, me),
            }
            if k > 0.02 {
                let name = if *e == Entry::Who { me.name.as_str() } else { e.name() };
                let name_ink = if *e == Entry::Who && !focused { theme::INK2 } else { ink };
                let nx = pad + 15.0 + 30.0 + 16.0 + if *e == Entry::Who { 1.0 } else { 0.0 };
                t.draw(r, SEMIBOLD, px(19.0, s), nx * s, (cy + 7.0) * s, name, alpha(name_ink, k));
            }
        }
    }
}

/// The profile's mark at the rail's top (`.rw-av`): a 32 px circle in its colour, its picture or initial in it.
fn avatar(r: &mut Renderer, t: &mut Text, s: f32, cx: f32, cy: f32, me: &Me) {
    let d = 32.0;
    let (x, y) = (cx - d / 2.0, cy - d / 2.0);
    r.rrect(x * s, y * s, d * s, d * s, d / 2.0 * s, alpha(me.color, 0.2));
    r.ring(x * s, y * s, d * s, d * s, d / 2.0 * s, 1.5 * s, alpha(me.color, 0.6));
    if me.face != 0 {
        let f = d * 0.62;
        r.glyph(me.face, (cx - f / 2.0) * s, (cy - f / 2.0) * s, f * s, f * s, [0.0, 0.0, 1.0, 1.0], me.color);
    } else {
        let letter: String = me.name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_default();
        let lw = t.width(BOLD, px(15.0, s), &letter);
        t.draw(r, BOLD, px(15.0, s), cx * s - lw / 2.0, (cy + 5.5) * s, &letter, if me.color[3] == 0 { BLACK } else { me.color });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rail_moves_opens_and_gives_the_focus_back() {
        let mut rail = Rail::default();
        assert_eq!(rail.entries().len(), 6);
        rail.guide = true;
        assert_eq!(rail.entries()[2], Entry::Guide);
        rail.enter(Entry::Search);
        assert_eq!(rail.focus, Some(3));
        rail.key(Button::Up);
        rail.key(Button::Up);
        rail.key(Button::Up);
        rail.key(Button::Up);
        assert_eq!(rail.focus, Some(0));
        rail.focus = Some(6);
        rail.key(Button::Down);
        assert_eq!(rail.focus, Some(6));
        assert!(matches!(rail.key(Button::Ok), RailMove::Open(Entry::Settings)));
        assert_eq!(rail.focus, None);
        rail.enter(Entry::Home);
        assert!(matches!(rail.key(Button::Right), RailMove::Leave));
    }

    #[test]
    fn the_column_is_centred_like_the_og() {
        let rail = Rail { guide: true, ..Rail::default() };
        // Seven entries: the profile at 285, Home at 375 (measured on the og page).
        assert_eq!(rail.top(0, 7), 285.0);
        assert_eq!(rail.top(1, 7), 375.0);
        assert_eq!(rail.top(6, 7), 725.0);
    }
}
