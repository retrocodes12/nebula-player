//! The featured carousel at the top of Home, as the web player has it: titles
//! from the first row to answer (or two from every row), shown full-bleed with
//! the title's logo, moving on by itself every few seconds while the focus is
//! on it. Settings › Home: Featured carousel, Featured changes every, Featured from.
use super::*;

/// The most titles the carousel holds.
const MOST: usize = 8;

#[derive(Default)]
pub(super) struct Featured {
    pub items: Vec<Item>,
    pub ix: usize,
    /// When the shown title came up.
    pub at: f32,
    /// Shown at all (Settings › Featured carousel), how often it moves on (0 = never), and from which rows.
    pub on: bool,
    pub every: f32,
    pub all_rows: bool,
    /// The focus is on its buttons: 0 = Details, 1 = My List.
    pub button: Option<usize>,
    /// The shown title is in My List.
    pub listed: bool,
    pub logo: u32,
    pub logo_key: u64,
    /// Which showing the logo texture belongs to, and its size in pixels.
    pub logo_for: u64,
    pub logo_wh: (u32, u32),
}

/// Logos are keyed from here, one key per showing.
pub(super) const LOGO_KEY: u64 = 1 << 59;

impl Featured {
    /// A catalog row's titles are offered: the first row fills it with five; with "All rows" every row gives two.
    pub fn consider(&mut self, items: &[Item]) {
        if !self.on || (!self.all_rows && !self.items.is_empty()) || self.items.len() >= MOST {
            return;
        }
        let have: Vec<String> = self.items.iter().map(|i| i.id.clone()).collect();
        let good = items.iter().filter(|x| !x.name.is_empty() && !(x.background.is_empty() && x.poster.is_empty()) && !have.contains(&x.id));
        self.items.extend(good.take(if self.all_rows { 2 } else { 5 }).cloned());
        self.items.truncate(MOST);
    }

    pub fn current(&self) -> Option<&Item> {
        self.items.get(self.ix)
    }
}

impl Home {
    /// The settings that shape the carousel, read once a frame.
    pub(super) fn featured_settings(&mut self, sv: &Services) {
        let on = crate::prefs::get(&sv.prefs, "hero") != serde_json::Value::Bool(false);
        if on != self.feat.on {
            self.feat.on = on;
            if !on {
                (self.feat.items, self.feat.button) = (Vec::new(), None);
            }
        }
        self.feat.every = match crate::prefs::text(&sv.prefs, "heroInterval").as_str() {
            "off" => 0.0,
            "6" => 6.0,
            "20" => 20.0,
            _ => 10.0,
        };
        self.feat.all_rows = crate::prefs::text(&sv.prefs, "heroSource") == "all";
        let shown = if self.feat.button.is_some() { self.feat.current().cloned() } else { self.focus_id.and_then(|(o, c)| self.rows.iter().find(|r| r.order == o).and_then(|r| r.cards.get(c)).map(|c| c.item.clone())) };
        self.feat.listed = shown.is_some_and(|it| sv.library.lock().is_ok_and(|d| crate::mylist::contains(&d, &it.kind, &it.id)));
    }

    /// Moves the carousel on when its time is up (only while the focus is on it).
    pub(super) fn featured_tick(&mut self) {
        let f = &mut self.feat;
        if f.button.is_some() && f.every > 0.0 && f.items.len() > 1 && self.now - f.at >= f.every {
            (f.ix, f.at) = ((f.ix + 1) % f.items.len(), self.now);
            self.hero.shown = None;
        }
    }

    /// A press while the focus is on the carousel's buttons.
    pub(super) fn featured_press(&mut self, b: Button, sv: &Services) -> Nav {
        let Some(at) = self.feat.button else { return Nav::Stay };
        self.touched = true;
        self.busy = true;
        match b {
            Button::Left if at == 0 => self.rail.focus = Some(0),
            Button::Left => self.feat.button = Some(0),
            Button::Right if at == 0 => self.feat.button = Some(1),
            // Down goes to the rows; the hero follows the card again.
            Button::Down if !self.rows.is_empty() => {
                self.feat.button = None;
                self.focus_row = 0;
                self.hero.shown = None;
                self.refocus();
            }
            Button::Ok => {
                let Some(item) = self.feat.current().cloned() else { return Nav::Stay };
                if at == 0 {
                    return Nav::Push(Box::new(Detail::new(item, sv)));
                }
                crate::mylist::toggle(&sv.agent, &sv.library, &item);
            }
            _ => {}
        }
        Nav::Stay
    }

    /// Up from the first row: onto the carousel, at the title it was showing.
    pub(super) fn featured_enter(&mut self) -> bool {
        if !self.feat.on || self.feat.items.is_empty() {
            return false;
        }
        (self.feat.button, self.feat.at) = (Some(0), self.now);
        self.hero.shown = None;
        self.target_y = 0.0;
        self.busy = true;
        true
    }

    /// The hero's picture and words for the carousel's title.
    pub(super) fn follow_featured(&mut self, t: &mut Text) {
        let Some(item) = self.feat.current().cloned() else { return };
        let id = (usize::MAX, self.feat.ix);
        if self.hero.shown == Some(id) {
            return;
        }
        let s = self.s;
        self.hero.shown = Some(id);
        self.hero.title = t.wrap(SEMIBOLD, px(crate::theme::DISPLAY, s), &item.name, 900.0 * s, 2);
        self.hero.desc = t.wrap(REGULAR, px(22.0, s), &item.description, 720.0 * s, 3);
        (self.hero.facts, self.hero.imdb) = (super::draw::meta_line(&item.facts), item.rating.clone());
        self.hero.text_at = self.now;
        self.hero.serial += 1;
        let art = if item.background.is_empty() { &item.poster } else { &item.background };
        self.pics.want(HERO_KEY | self.hero.serial, art, (1138.0 * s) as u32, (640.0 * s) as u32);
        self.feat.logo_key = LOGO_KEY | self.hero.serial;
        if !item.logo.is_empty() {
            self.pics.want_logo(self.feat.logo_key, &item.logo, (560.0 * s) as u32, (170.0 * s) as u32);
        }
    }
}
