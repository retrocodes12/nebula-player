//! Home: a spotlight hero over rows of posters, moved with the remote's arrows.
//! All measures are in 1080p units and scaled to the real screen when drawn.
mod draw;
mod featured;
mod hero;
mod pointer;
mod resume;

use crate::addon::{Item, Row};
use crate::card::{draw_card, draw_wide, Card, Tex, CARD_H, CARD_W};
use crate::detail::Detail;
use crate::library::Library;
use crate::rail::{Rail, RailMove};
use crate::search::Search;
use crate::settings::Settings;
use crate::images::{Picture, Pictures, Reply};
use crate::render::{alpha, Renderer, BLACK, WHITE};
use crate::text::{Text, REGULAR, SEMIBOLD};
use crate::theme;
use crate::ui::{ease_unit, px, Button, Nav, Screen, Services, CONTENT_X, INK_DIM};
use std::collections::VecDeque;

/// Where the focused row stands, under the hero (which stays put, Nuvio's way: rows above the focused one go).
const HERO_H: f32 = 500.0;
const HERO_IMG_H: f32 = 640.0;
const ROW_H: f32 = 478.0;
const CARDS_TOP: f32 = 60.0;
const GAP: f32 = 24.0;
const PITCH: f32 = CARD_W + GAP;
/// Pixels sent to the GPU in one frame at most, so a big picture never costs a frame.
const UPLOAD_BUDGET: i64 = 700_000;
/// Poster textures kept at once; the least recently drawn give way.
const MAX_POSTERS: usize = 180;
const HERO_DWELL: f32 = 0.28;
const HERO_KEY: u64 = 1 << 60;


/// A row of wide cards (Continue Watching): their size, and the room the row takes.
const WIDE_W: f32 = 410.0;
const WIDE_H: f32 = 231.0;
const WIDE_ROW_H: f32 = 326.0;

struct RowView {
    order: usize,
    /// Raised when the row's cards are replaced: pictures asked for before then are not theirs.
    gen: u64,
    title: String,
    more: Option<crate::addon::More>,
    cards: Vec<Card>,
    focus: usize,
    scroll: f32,
    /// How fast `scroll` is moving (its spring).
    glide: f32,
    target: f32,
}

impl RowView {
    /// Continue Watching shows wide cards (the title's backdrop) instead of posters.
    fn wide(&self) -> bool {
        self.order == 0
    }

    fn pitch(&self) -> f32 {
        if self.wide() {
            WIDE_W + GAP
        } else {
            PITCH
        }
    }

    fn height(&self) -> f32 {
        if self.wide() {
            WIDE_ROW_H
        } else {
            ROW_H
        }
    }
}

struct Upload {
    key: u64,
    pic: Picture,
    tex: u32,
    row: u32,
}

#[derive(Default)]
struct Hero {
    /// When the focus last moved: the hero follows once it has rested.
    since: f32,
    shown: Option<(usize, usize)>,
    title: Vec<String>,
    desc: Vec<String>,
    /// The line under the title, Nuvio's way ("Movie • Action • 1h 40m • 2026"), and the IMDb rating.
    facts: String,
    imdb: String,
    text_at: f32,
    serial: u64,
    /// The next title's words, waiting for its picture (`hero.rs`), and the showing of the words now up.
    waiting: Option<hero::Waiting>,
    words_serial: u64,
    /// The picture of words that went up without it: (showing, address, since).
    late: Option<(u64, String, f32)>,
    tex: u32,
    old: u32,
    tex_at: f32,
}

impl Hero {
    /// How much the old picture shows: all of it under a new one, fading out when no new one came.
    fn old_alpha(&self, now: f32) -> f32 {
        if self.tex != 0 { 1.0 } else { 1.0 - ((now - self.tex_at) / 0.4).clamp(0.0, 1.0) }
    }
}

pub struct Home {
    rows: Vec<RowView>,
    focus_row: usize,
    focus_id: Option<(usize, usize)>,
    prev_id: Option<(usize, usize)>,
    focus_t: f32,
    prev_t: f32,
    scroll_y: f32,
    glide_y: f32,
    target_y: f32,
    hero: Hero,
    feat: featured::Featured,
    /// Textures let go, deleted at the next pump (where the renderer is at hand).
    gone: Vec<u32>,
    uploads: VecDeque<Upload>,
    posters: usize,
    last_ready: f32,
    now: f32,
    frame: u64,
    s: f32,
    busy: bool,
    /// A key has been pressed since launch.
    touched: bool,
    rail: Rail,
    pics: Pictures,
    pub message: String,
}

impl Home {
    pub fn new(screen_h: f32, pics: Pictures) -> Home {
        Home {
            rows: Vec::new(),
            focus_row: 0,
            focus_id: None,
            prev_id: None,
            focus_t: 0.0,
            prev_t: 0.0,
            scroll_y: 0.0,
            glide_y: 0.0,
            target_y: 0.0,
            hero: Hero::default(),
            gone: Vec::new(),
            feat: featured::Featured { on: true, ..Default::default() },
            uploads: VecDeque::new(),
            posters: 0,
            last_ready: -1.0,
            now: 0.0,
            frame: 0,
            s: screen_h / 1080.0,
            busy: true,
            touched: false,
            rail: Rail::default(),
            pics,
            message: String::new(),
        }
    }

    pub fn add_row(&mut self, row: Row) {
        if row.order != 0 {
            self.feat.consider(&row.items);
        }
        let at = self.rows.iter().position(|r| r.order > row.order).unwrap_or(self.rows.len());
        let mut parts = row.parts.into_iter();
        let cards = row.items.into_iter().map(|item| Card { item, tex: Tex::None, label: None, part: parts.next().unwrap_or(0.0) }).collect();
        self.rows.insert(at, RowView { order: row.order, gen: 0, title: row.title, more: row.more, cards, focus: 0, scroll: 0.0, glide: 0.0, target: 0.0 });
        if !self.touched {
            // Nobody has moved yet: the focus belongs to the carousel, or to the top row, whichever answered first.
            self.focus_row = 0;
            if self.feat.button.is_none() && self.featured_enter() {
                return;
            }
        } else if at <= self.focus_row && self.rows.len() > 1 {
            // A row arriving above the focused one must not move the focus off its row.
            self.focus_row += 1;
        }
        self.refocus();
    }

    /// Empties Home for another account's add-ons, giving the GPU its pictures back.
    pub fn reset(&mut self, r: &mut Renderer) {
        for card in self.rows.drain(..).flat_map(|row| row.cards) {
            if let Tex::Ready { tex, .. } = card.tex {
                r.delete_texture(tex);
            }
        }
        for tex in [std::mem::take(&mut self.hero.tex), std::mem::take(&mut self.hero.old)] {
            if tex != 0 {
                r.delete_texture(tex);
            }
        }
        for u in self.uploads.drain(..) {
            if u.tex != 0 {
                r.delete_texture(u.tex);
            }
        }
        self.hero = Hero::default();
        if self.feat.logo != 0 {
            r.delete_texture(self.feat.logo);
        }
        self.feat = featured::Featured { on: self.feat.on, ..Default::default() };
        (self.posters, self.focus_row, self.focus_id, self.prev_id, self.touched) = (0, 0, None, None, false);
        (self.scroll_y, self.glide_y, self.target_y, self.busy) = (0.0, 0.0, 0.0, true);
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn poster_count(&self) -> usize {
        self.posters
    }

    /// The first row's visible posters are all on screen.
    pub fn ready(&self) -> bool {
        self.rows.first().is_some_and(|r| r.cards.iter().take(6).all(|c| matches!(c.tex, Tex::Ready { .. } | Tex::Failed)))
    }

    /// A press of the remote. Arrows move the focus, OK opens the title, Back leaves the app.
    pub fn press(&mut self, b: Button, sv: &Services) -> Nav {
        if self.rail.focus.is_some() {
            self.busy = true;
            return match self.rail.key(b) {
                RailMove::Open(1) => Nav::Push(Box::new(Search::new(sv))),
                RailMove::Open(2) => Nav::Push(Box::new(Library::new(sv))),
                RailMove::Open(3) => Nav::Push(Box::new(crate::guide::Guide::new(sv))),
                RailMove::Open(4) => Nav::Push(Box::new(crate::addons::Addons::new(sv))),
                RailMove::Open(_) => Nav::Push(Box::new(Settings::new(sv))),
                _ => Nav::Stay,
            };
        }
        if matches!(b, Button::Back | Button::Exit) {
            return Nav::Quit;
        }
        if self.feat.button.is_some() {
            return self.featured_press(b, sv);
        }
        if b == Button::Up && self.focus_row == 0 && self.featured_enter() {
            self.touched = true;
            return Nav::Stay;
        }
        // Left from the first card (or from an empty Home) goes to the rail.
        if b == Button::Left && self.rows.get(self.focus_row).map_or(true, |row| row.focus == 0) {
            self.rail.focus = Some(0);
            self.busy = true;
            return Nav::Stay;
        }
        if self.rows.is_empty() {
            return Nav::Stay;
        }
        self.touched = true;
        let rows = self.rows.len();
        let row = &mut self.rows[self.focus_row];
        match b {
            Button::Right if row.focus + 1 < row.cards.len() => row.focus += 1,
            // Right past a row's last card opens the whole catalog.
            Button::Right if row.more.is_some() => return Nav::Push(Box::new(crate::catalog::Catalog::new(&row.title, row.more.clone().unwrap(), sv))),
            Button::Left if row.focus > 0 => row.focus -= 1,
            Button::Down if self.focus_row + 1 < rows => self.focus_row += 1,
            Button::Up if self.focus_row > 0 => self.focus_row -= 1,
            Button::Ok => return Nav::Push(Box::new(Detail::new(row.cards[row.focus].item.clone(), sv))),
            _ => return Nav::Stay,
        }
        self.refocus();
        Nav::Stay
    }

    /// Where row `ri` starts, from the top of the page.
    fn row_top(&self, ri: usize) -> f32 {
        HERO_H + self.rows[..ri.min(self.rows.len())].iter().map(RowView::height).sum::<f32>()
    }

    fn refocus(&mut self) {
        let top = self.row_top(self.focus_row);
        let row = &mut self.rows[self.focus_row];
        let pitch = row.pitch();
        let total = row.cards.len() as f32 * pitch - GAP;
        let room = 1920.0 - CONTENT_X - 42.0;
        row.target = (row.focus as f32 * pitch).min((total - room).max(0.0));
        self.target_y = top - HERO_H;
        self.mark_focus();
    }

    /// The focused card is the one lit (without moving the page: the pointer's way).
    fn mark_focus(&mut self) {
        let Some(row) = self.rows.get(self.focus_row) else { return };
        let id = (row.order, row.focus);
        if self.focus_id != Some(id) {
            self.prev_id = self.focus_id;
            self.prev_t = self.focus_t;
            self.focus_id = Some(id);
            self.focus_t = 0.0;
            self.hero.since = self.now;
        }
        self.busy = true;
    }

    pub fn update(&mut self, dt: f32, now: f32) {
        self.now = now;
        self.frame += 1;
        let mut busy = crate::ui::spring(&mut self.scroll_y, &mut self.glide_y, self.target_y, crate::ui::GLIDE, dt);
        for row in &mut self.rows {
            busy |= crate::ui::spring(&mut row.scroll, &mut row.glide, row.target, crate::ui::GLIDE, dt);
        }
        busy |= ease_unit(&mut self.focus_t, 1.0, 20.0, dt);
        busy |= ease_unit(&mut self.prev_t, 0.0, 20.0, dt);
        busy |= now - self.hero.tex_at < 0.45 || now - self.hero.text_at < 0.3 || now - self.last_ready < 0.35 || self.hero.waiting.is_some() || now - self.feat.logo_at < 0.3;
        self.featured_tick();
        let wanted = if self.feat.button.is_some() { Some((usize::MAX, self.feat.ix)) } else { self.focus_id };
        busy |= wanted != self.hero.shown || !self.uploads.is_empty();
        busy |= self.rail.update(dt);
        self.busy = busy;
    }

    fn card_mut(&mut self, key: u64) -> Option<&mut Card> {
        let (gen, order, col) = ((key >> 40) & 0xFFFFF, ((key >> 20) & 0xFFFFF) as usize, (key & 0xFFFFF) as usize);
        self.rows.iter_mut().find(|r| r.order == order && r.gen == gen)?.cards.get_mut(col)
    }

    /// Takes finished pictures, feeds the GPU within the frame's budget and asks
    /// for what the screen needs next. True when something on screen changed.
    pub fn pump(&mut self, r: &mut Renderer, t: &mut Text) -> bool {
        let mut changed = false;
        while let Some(reply) = self.pics.poll() {
            match reply {
                Reply::Ready(key, pic) => self.uploads.push_back(Upload { key, pic, tex: 0, row: 0 }),
                Reply::Missed(key, stale) if key & HERO_KEY == 0 => {
                    if let Some(c) = self.card_mut(key) {
                        c.tex = if stale { Tex::None } else { Tex::Failed };
                        changed = true;
                    }
                }
                // The hero's picture or logo cannot be had: the words waiting for it go up without it.
                Reply::Missed(key, stale) => self.hero_missed(key, stale),
            }
        }
        for tex in self.gone.drain(..) {
            r.delete_texture(tex);
        }
        let mut budget = UPLOAD_BUDGET;
        while budget > 0 {
            let Some(u) = self.uploads.front_mut() else { break };
            let per_row = u.pic.w as usize * u.pic.ch;
            // A picture goes up whole, in one call: filled a few rows a frame, the TV's driver kept only the last
            // rows sent and showed an older poster's memory above them (cards half one poster, half another).
            if u.tex == 0 {
                u.tex = r.texture(u.pic.w as i32, u.pic.h as i32, u.pic.format(), Some(&u.pic.rgb));
            }
            u.row = u.pic.h;
            budget -= (u.pic.h as usize * per_row) as i64;
            if u.row < u.pic.h {
                break;
            }
            let u = self.uploads.pop_front().unwrap();
            self.finish_upload(r, u);
            changed = true;
        }
        if self.feat.button.is_some() {
            self.follow_featured(t);
        } else {
            self.follow_hero(t);
        }
        self.hero_words();
        self.ask_posters();
        self.trim_posters(r);
        changed
    }

    fn finish_upload(&mut self, r: &mut Renderer, u: Upload) {
        let (now, frame) = (self.now, self.frame);
        if u.key & featured::LOGO_KEY != 0 && u.key & HERO_KEY == 0 {
            if u.key == self.feat.logo_key {
                if self.feat.logo != 0 {
                    r.delete_texture(self.feat.logo);
                }
                (self.feat.logo, self.feat.logo_for, self.feat.logo_wh) = (u.tex, u.key, (u.pic.w, u.pic.h));
                self.feat.logo_at = now;
            } else {
                r.delete_texture(u.tex);
            }
            return;
        }
        if u.key & HERO_KEY != 0 {
            if u.key != HERO_KEY | self.hero.serial {
                r.delete_texture(u.tex); // the focus moved on while this one loaded
                return;
            }
            // Held for its words; come after they went up, it goes up at once.
            match self.hero.waiting.as_mut() {
                Some(w) if w.serial() == self.hero.serial => w.pic = u.tex,
                _ => self.picture_up(u.tex),
            }
            return;
        }
        match self.card_mut(u.key) {
            Some(c) if !matches!(c.tex, Tex::Ready { .. }) => {
                c.tex = Tex::Ready { tex: u.tex, at: now, used: frame };
                self.posters += 1;
                self.last_ready = now;
            }
            _ => r.delete_texture(u.tex),
        }
    }

    /// The hero follows the focused card once the focus has rested on it.
    fn follow_hero(&mut self, t: &mut Text) {
        let Some(id) = self.focus_id else { return };
        if self.hero.shown == Some(id) || self.now - self.hero.since < HERO_DWELL {
            return;
        }
        let Some(item) = self.rows.iter().find(|r| r.order == id.0).and_then(|r| r.cards.get(id.1)).map(|c| c.item.clone()) else { return };
        self.show_in_hero(&item, id, t);
    }

    fn ask_posters(&mut self) {
        let s = self.s;
        let (focus, frame) = (self.focus_row, self.frame);
        // The focused row is asked last: among requests of one frame the newest is fetched first.
        let near = [focus + 2, focus.wrapping_sub(1), focus + 1, focus];
        for ri in near {
            let Some(row) = self.rows.get_mut(ri) else { continue };
            let (pitch, wide) = (row.pitch(), row.wide());
            let (w, h) = if wide { ((WIDE_W * s) as u32, (WIDE_H * s) as u32) } else { ((CARD_W * s) as u32, (CARD_H * s) as u32) };
            let first = (row.target.min(row.scroll) / pitch) as usize;
            let last = ((row.target.max(row.scroll) / pitch) as usize + 9).min(row.cards.len());
            for col in (first.saturating_sub(1)..last).rev() {
                let key = row.gen << 40 | (row.order as u64) << 20 | col as u64;
                let c = &mut row.cards[col];
                // A wide card shows the backdrop; a title without one falls back to its poster, cropped.
                let url = if wide && !c.item.background.is_empty() { &c.item.background } else { &c.item.poster };
                match c.tex {
                    Tex::None if url.is_empty() => c.tex = Tex::Failed,
                    Tex::None | Tex::Asked => {
                        self.pics.want(key, url, w, h);
                        c.tex = Tex::Asked;
                    }
                    // Loaded ahead of need: counts as in use, or it would be dropped and fetched again for ever.
                    Tex::Ready { ref mut used, .. } => *used = frame,
                    Tex::Failed => {}
                }
            }
        }
    }

    fn trim_posters(&mut self, r: &mut Renderer) {
        while self.posters > MAX_POSTERS {
            let frame = self.frame;
            let oldest = self.rows.iter_mut().flat_map(|row| row.cards.iter_mut()).filter(|c| matches!(c.tex, Tex::Ready { used, .. } if used + 2 < frame)).min_by_key(|c| match c.tex {
                Tex::Ready { used, .. } => used,
                _ => u64::MAX,
            });
            let Some(c) = oldest else { break };
            if let Tex::Ready { tex, .. } = c.tex {
                r.delete_texture(tex);
            }
            c.tex = Tex::None;
            self.posters -= 1;
        }
    }
}

impl Screen for Home {
    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        self.press(b, sv)
    }

    fn update(&mut self, dt: f32, sv: &Services) -> bool {
        self.featured_settings(sv);
        Home::update(self, dt, sv.now);
        self.busy
    }

    fn pump(&mut self, r: &mut Renderer, t: &mut Text, _sv: &Services) -> bool {
        Home::pump(self, r, t)
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, _sv: &Services) {
        Home::draw(self, r, t);
    }

    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        self.point_at(id)
    }

    fn click(&mut self, id: Option<u64>, sv: &Services) -> Nav {
        self.click_at(id, sv)
    }
}

