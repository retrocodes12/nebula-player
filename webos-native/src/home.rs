//! Home: a spotlight hero over rows of posters, moved with the remote's arrows.
//! All measures are in 1080p units and scaled to the real screen when drawn.
mod draw;
pub use draw::{cover_uv, BG};
mod featured;
mod hero;
mod pointer;
mod resume;

use crate::addon::{Item, Row};
use crate::card::{draw_card, draw_wide, Card, Tex, CARD_H, CARD_W};
use crate::detail::Detail;
use crate::images::{Picture, Pictures, Reply};
use crate::render::{alpha, Renderer, WHITE};
use crate::text::{Text, REGULAR, SEMIBOLD};
use crate::theme;
use crate::ui::{ease_unit, px, Button, Nav, Screen, Services, CONTENT_X};
use std::collections::VecDeque;

/// Where the lit row's head stands: 6 px into the rows' window under the hero (the og scrolls it there).
const FOCUS_HEAD: f32 = draw::ROWS_TOP + 6.0;
/// Cards in a row are this far apart (`html.tv .hrow .card { margin-right: 24px }`).
const GAP: f32 = 24.0;
const PITCH: f32 = CARD_W + GAP;
/// Pixels sent to the GPU in one frame at most, so a big picture never costs a frame.
const UPLOAD_BUDGET: i64 = 700_000;
/// Poster textures kept at once; the least recently drawn give way.
const MAX_POSTERS: usize = 180;
const HERO_DWELL: f32 = 0.28;
const HERO_KEY: u64 = 1 << 60;


/// A row of wide cards (Continue Watching: `html.tv .hrow .card.cw`, 400 wide, 16:9).
const WIDE_W: f32 = 400.0;
const WIDE_H: f32 = 225.0;
/// A poster's caption under it: 9 px, a line or two of 22.95, 2 px and the year's line (`.card-label`, `.card-sub`).
const CAPTION_1: f32 = 9.0 + 22.95 + 2.0 + 19.5;

struct RowView {
    order: usize,
    /// Raised when the row's cards are replaced: pictures asked for before then are not theirs.
    gen: u64,
    title: String,
    /// The add-on it comes from ("from Cinemeta" under its name).
    from: String,
    more: Option<crate::addon::More>,
    /// The focus is on its "See all".
    see_all: bool,
    /// A caption of two lines is among its cards (the row is that much taller).
    two_lines: bool,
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

    /// Its head: the name (34), and "from …" under it (58 in all).
    fn head_h(&self) -> f32 {
        if self.from.is_empty() { 34.0 } else { 58.0 }
    }

    /// From its head's top to the foot of its row (`.rowhead` + 6, `.hrow` padding 14 + the cards + 22).
    fn height(&self) -> f32 {
        let cards = if self.wide() { WIDE_H } else { CARD_H + CAPTION_1 + if self.two_lines { 22.95 } else { 0.0 } };
        self.head_h() + 6.0 + 14.0 + cards + 22.0
    }
}

struct Upload {
    key: u64,
    pic: Picture,
    tex: u32,
    row: u32,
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
    hero: hero::Hero,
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
    /// The app's rail has the focus (no card is lit meanwhile).
    pub rail_open: bool,
    pics: Pictures,
    pub message: String,
    /// A held OK's actions on a Continue Watching card (`cw_sheet`), and the card they are for.
    sheet: Option<(crate::sheet::Sheet, Item)>,
    /// A mark or a removal changed progress: Continue Watching is worked out again at the next pump.
    cw_dirty: bool,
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
            hero: hero::Hero::default(),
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
            rail_open: false,
            pics,
            message: String::new(),
            sheet: None,
            cw_dirty: false,
        }
    }

    pub fn add_row(&mut self, row: Row) {
        if row.order != 0 {
            self.feat.consider(&row.items);
        }
        let at = self.rows.iter().position(|r| r.order > row.order).unwrap_or(self.rows.len());
        let mut parts = row.parts.into_iter();
        let cards = row.items.into_iter().map(|item| Card { item, tex: Tex::None, label: None, part: parts.next().unwrap_or(0.0) }).collect();
        self.rows.insert(at, RowView { order: row.order, gen: 0, title: row.title, from: row.from, more: row.more, see_all: false, two_lines: false, cards, focus: 0, scroll: 0.0, glide: 0.0, target: 0.0 });
        if !self.touched {
            // Nobody has moved yet: the focus is on the top row's first card (the og's), the hero showing it.
            self.focus_row = 0;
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
        let held = self.hero.waiting.take().map_or(0, |w| w.pic);
        for tex in [std::mem::take(&mut self.hero.tex), std::mem::take(&mut self.hero.old), held].into_iter().chain(self.gone.drain(..)) {
            if tex != 0 {
                r.delete_texture(tex);
            }
        }
        for u in self.uploads.drain(..) {
            if u.tex != 0 {
                r.delete_texture(u.tex);
            }
        }
        self.hero = hero::Hero::default();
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
        if matches!(b, Button::Back | Button::Exit) {
            return Nav::Quit;
        }
        if self.sheet.is_some() {
            return self.cw_sheet_press(b, sv);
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
            self.busy = true;
            return Nav::Rail;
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
            // A half-watched title opens its streams to go on (the og's Continue Watching); any other, its page.
            Button::Ok if row.wide() => return Nav::Push(Box::new(crate::streams::Streams::resume(&row.cards[row.focus].item, sv))),
            Button::Hold if row.wide() => {
                let item = row.cards[row.focus].item.clone();
                self.sheet = Some((cw_sheet(&item), item));
                return Nav::Stay;
            }
            Button::Ok => return Nav::Push(Box::new(Detail::new(row.cards[row.focus].item.clone(), sv))),
            _ => return Nav::Stay,
        }
        self.refocus();
        Nav::Stay
    }

    /// The space over row `ri`'s head (`.rowhead` margins: 12 for the first of a block, 22 after a row).
    fn margin(&self, ri: usize) -> f32 {
        if ri == 0 || self.rows[ri - 1].wide() { 12.0 } else { 22.0 }
    }

    /// Where row `ri`'s head starts, on the page (before scrolling).
    fn row_top(&self, ri: usize) -> f32 {
        let ri = ri.min(self.rows.len());
        draw::ROWS_TOP + (0..ri).map(|j| self.margin(j) + self.rows[j].height()).sum::<f32>() + if ri < self.rows.len() { self.margin(ri) } else { 0.0 }
    }

    fn refocus(&mut self) {
        let top = self.row_top(self.focus_row);
        let row = &mut self.rows[self.focus_row];
        let pitch = row.pitch();
        let total = row.cards.len() as f32 * pitch - GAP;
        let room = 1920.0 - CONTENT_X - 42.0;
        row.target = (row.focus as f32 * pitch).min((total - room).max(0.0));
        self.target_y = (top - FOCUS_HEAD).max(0.0);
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
        if self.feat.button.is_some() && self.feat.spot.is_none() {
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
            let k = u.pic.w as f32 / u.pic.h.max(1) as f32;
            match self.hero.waiting.as_mut() {
                Some(w) if w.serial() == self.hero.serial => (w.pic, w.pic_k) = (u.tex, k),
                _ => self.picture_up(u.tex, k),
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

/// A Continue Watching card's actions (the web player's sheet on a held card).
const CW_RESUME: u8 = 1;
const CW_OVER: u8 = 2;
const CW_DETAILS: u8 = 3;
const CW_WATCHED: u8 = 4;
const CW_REMOVE: u8 = 5;

pub fn cw_sheet(item: &Item) -> crate::sheet::Sheet {
    let items = vec![
        ("Resume".to_string(), CW_RESUME, false),
        ("Start over".to_string(), CW_OVER, false),
        ("View details".to_string(), CW_DETAILS, false),
        ("Mark as watched".to_string(), CW_WATCHED, false),
        ("Remove from Continue Watching".to_string(), CW_REMOVE, true),
    ];
    crate::sheet::Sheet::new(&item.name, &item.note, items)
}

/// What a Continue Watching action does; true when progress changed (the row is worked out again). Shared with the
/// Library's Continue Watching tab.
pub fn cw_act(action: u8, item: &Item, sv: &Services) -> (Nav, bool) {
    let (kind, id) = crate::streams::card_target(item);
    match action {
        CW_RESUME => (Nav::Push(Box::new(crate::streams::Streams::resume(item, sv))), false),
        CW_OVER => (Nav::Push(Box::new(crate::streams::Streams::resume(item, sv).start_over())), false),
        CW_DETAILS => {
            let show = Item { id: item.id.split(':').next().unwrap_or("").to_string(), ..item.clone() };
            (Nav::Push(Box::new(Detail::new(show, sv))), false)
        }
        CW_WATCHED => {
            crate::progress::mark_watched(&sv.agent, &sv.progress, &kind, &id);
            (Nav::Stay, true)
        }
        CW_REMOVE => {
            crate::progress::mark_unwatched(&sv.agent, &sv.progress, &kind, &id);
            (Nav::Stay, true)
        }
        _ => (Nav::Stay, false),
    }
}

impl Home {
    fn cw_sheet_press(&mut self, b: Button, sv: &Services) -> Nav {
        let Some((sheet, item)) = &mut self.sheet else { return Nav::Stay };
        let nav = match sheet.key(b) {
            crate::sheet::Pick::Stay => return Nav::Stay,
            crate::sheet::Pick::Closed => Nav::Stay,
            crate::sheet::Pick::Chose(a) => {
                let (nav, changed) = cw_act(a, item, sv);
                self.cw_dirty |= changed;
                nav
            }
        };
        self.sheet = None;
        self.busy = true;
        nav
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

    fn pump(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) -> bool {
        if std::mem::take(&mut self.cw_dirty) {
            let doc = sv.progress.lock().map(|d| d.to_string()).unwrap_or_default();
            self.set_continue(r, crate::account::continue_watching(&doc));
        }
        Home::pump(self, r, t)
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let (kind, id) = &self.hero.item;
        self.hero.listed = !id.is_empty() && sv.library.lock().is_ok_and(|d| crate::mylist::contains(&d, kind, id));
        Home::draw(self, r, t);
        if let Some((sheet, _)) = &self.sheet {
            sheet.draw(r, t, self.s);
        }
    }

    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        if let Some((sheet, _)) = &mut self.sheet {
            return crate::point::zone(id) == crate::sheet::ZONE && sheet.point(crate::point::n(id));
        }
        self.point_at(id)
    }

    fn click(&mut self, id: Option<u64>, sv: &Services) -> Nav {
        if let Some((sheet, _)) = &mut self.sheet {
            return match id.filter(|id| crate::point::zone(*id) == crate::sheet::ZONE) {
                Some(id) => {
                    sheet.point(crate::point::n(id));
                    self.cw_sheet_press(Button::Ok, sv)
                }
                None => {
                    self.sheet = None;
                    Nav::Stay
                }
            };
        }
        self.click_at(id, sv)
    }

    fn holds(&self) -> bool {
        self.sheet.is_none() && self.feat.button.is_none() && !self.rail_open && self.rows.get(self.focus_row).is_some_and(|r| r.wide() && !r.cards.is_empty())
    }

    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Here(crate::rail::Entry::Home)
    }
}

