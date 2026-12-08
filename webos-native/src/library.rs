//! Library, the og's way on a TV (`#view-library`): the page's title, the tabs in a
//! segmented pill (My List, Continue Watching, Upcoming, On your computer), the
//! chosen one's name with its count, and its titles in a grid.
use crate::account;
use crate::addon::{self, Item};
use crate::detail::Detail;
use crate::grid::{Grid, Move};
use crate::render::{Renderer, BLACK, WHITE};
use crate::text::{Text, BOLD, MONO_WIDE, REGULAR, SEMIBOLD};
use crate::theme::{self, INK, INK2, INK3, LEFT};
use crate::ui::{px, Button, Nav, Screen, Services, CONTENT_X};
use std::sync::mpsc::{channel, Receiver};

const TABS: [&str; 5] = ["My List", "Continue Watching", "Upcoming", "Friends", "On your computer"];
const TABS_Y: f32 = 111.0;
const HEAD_Y: f32 = 188.0;
const GRID_Y: f32 = 234.0;
const TAB: u64 = 2;
const EMPTY: u64 = 3;

pub struct Library {
    grid: Grid,
    /// The tab chosen, and whether the focus is on the tabs (which one).
    tab: usize,
    on_tabs: Option<usize>,
    /// The empty list's "Browse Home" has the focus.
    on_empty: bool,
    list: Option<Vec<Item>>,
    rx: Option<Receiver<Vec<Item>>>,
    up_rx: Option<Receiver<Vec<Item>>>,
    upcoming: Option<Vec<Item>>,
    /// A computer shares its downloads: "On your computer" is a tab (the og shows it only then).
    pc: bool,
    pc_rx: Option<Receiver<bool>>,
    /// The tab changed: the grid takes its titles at the next pump (that has the renderer).
    refill: bool,
    status: String,
    /// A held OK's actions on the lit title (My List or Continue Watching), and the title.
    sheet: Option<(crate::sheet::Sheet, Item)>,
}

/// My List's actions on a held title.
const LIST_DETAILS: u8 = 1;
const LIST_REMOVE: u8 = 2;

/// The og's Upcoming: the episodes of the saved shows (25 at most) out from eight days ago to 45 days ahead,
/// soonest first, 60 at most; a card each, its episode and date under its name.
fn upcoming(agent: ureq::Agent, addons: Vec<std::sync::Arc<addon::Addon>>, shows: Vec<Item>) -> Receiver<Vec<Item>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        crate::ui::background();
        let (floor, horizon) = (crate::ui::date_in(-8), crate::ui::date_in(45));
        let mut out: Vec<(String, Item)> = Vec::new();
        for show in shows.into_iter().filter(|i| i.kind == "series").take(25) {
            let (mtx, mrx) = channel();
            addon::fetch_meta(agent.clone(), addons.clone(), show.clone(), mtx);
            let Ok(Some(meta)) = mrx.recv() else { continue };
            for e in meta.episodes.iter().filter(|e| !e.released.is_empty() && e.released.as_str() >= floor.as_str() && e.released.as_str() <= horizon.as_str()) {
                let mut card = show.clone();
                card.year = format!("S{} E{} \u{b7} {}", e.season, e.number, crate::detail::date_words(&e.released));
                out.push((e.released.clone(), card));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        let _ = tx.send(out.into_iter().take(60).map(|(_, i)| i).collect());
    });
    rx
}

impl Library {
    pub fn new(sv: &Services) -> Library {
        let grid = Grid::new(&sv.loader, 6, CONTENT_X, GRID_Y).on_page(1728.0, 1060.0);
        let (ptx, prx) = channel();
        let agent = sv.agent.clone();
        std::thread::spawn(move || {
            let _ = ptx.send(crate::pc::find(&agent).is_some());
        });
        let mut me = Library { grid, tab: 0, on_tabs: None, on_empty: false, list: None, rx: None, up_rx: None, upcoming: None, pc: false, pc_rx: Some(prx), refill: false, status: String::new(), sheet: None };
        match account::load_creds() {
            // Without a profile My List is this TV's own, kept here.
            None => {
                let doc = sv.library.lock().map(|d| d.to_string()).unwrap_or_default();
                me.list = Some(account::library(&doc));
                me.refill = true;
            }
            Some(creds) => {
                let (tx, rx) = channel();
                let agent = sv.agent.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(account::kv_get(&agent, &creds, &account::vkey("library")).map(|doc| account::library(&doc)).unwrap_or_default());
                });
                me.rx = Some(rx);
                me.status = "Loading My List\u{2026}".into();
            }
        }
        me
    }

    /// The chosen tab's titles, as the grid shows them.
    fn fill(&mut self, r: &mut Renderer, sv: &Services) {
        let items: Vec<Item> = match self.tab {
            0 => self.list.clone().unwrap_or_default(),
            1 => {
                let doc = sv.progress.lock().map(|d| d.to_string()).unwrap_or_default();
                account::continue_watching(&doc).into_iter().map(|(i, _)| i).collect()
            }
            _ => self.upcoming.clone().unwrap_or_default(),
        };
        self.status = match (self.tab, items.is_empty()) {
            (0, true) if self.list.is_some() => String::new(),
            (1, true) => "Nothing to continue yet.".into(),
            (2, true) if self.upcoming.is_none() => "Looking for new episodes\u{2026}".into(),
            (2, true) => "No new episodes coming for the series on My List.".into(),
            (_, false) => String::new(),
            _ => self.status.clone(),
        };
        self.grid.set(r, &sv.loader, items);
    }

    fn choose(&mut self, tab: usize, sv: &Services) -> Nav {
        if tab == 3 {
            return Nav::Push(Box::new(crate::friends::Friends::new(sv)));
        }
        if tab == 4 {
            return Nav::Push(Box::new(crate::pc::Pc::new(sv)));
        }
        self.tab = tab;
        if tab == 2 && self.up_rx.is_none() && self.upcoming.is_none() {
            self.up_rx = Some(upcoming(sv.agent.clone(), sv.addons.clone(), self.list.clone().unwrap_or_default()));
        }
        self.refill = true;
        Nav::Stay
    }
}

impl Screen for Library {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Here(crate::rail::Entry::Library)
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        if self.sheet.is_some() {
            return self.sheet_key(b, sv);
        }
        if matches!(b, Button::Back | Button::Exit) {
            return Nav::Pop;
        }
        let empty_list = self.tab == 0 && self.list.as_ref().is_some_and(|l| l.is_empty());
        if let Some(at) = self.on_tabs {
            match b {
                Button::Left if at == 0 => return Nav::Rail,
                Button::Left => self.on_tabs = Some(at - 1),
                Button::Right if at + 1 < self.tabs() => self.on_tabs = Some(at + 1),
                Button::Ok => return self.choose(at, sv),
                Button::Down if empty_list => (self.on_tabs, self.on_empty) = (None, true),
                Button::Down if !self.grid.is_empty() => {
                    self.on_tabs = None;
                    self.grid.enter();
                }
                _ => {}
            }
            return Nav::Stay;
        }
        if self.on_empty {
            return match b {
                Button::Up => {
                    (self.on_empty, self.on_tabs) = (false, Some(self.tab));
                    Nav::Stay
                }
                Button::Left => Nav::Rail,
                Button::Ok => Nav::Pop,
                _ => Nav::Stay,
            };
        }
        if b == Button::Hold {
            if let Some(item) = self.grid.focused().cloned() {
                let sheet = match self.tab {
                    0 => crate::sheet::Sheet::new(&item.name, "", vec![("View details".into(), LIST_DETAILS, false), ("Remove from My List".into(), LIST_REMOVE, true)]),
                    _ => crate::home::cw_sheet(&item),
                };
                self.sheet = Some((sheet, item));
            }
            return Nav::Stay;
        }
        match self.grid.key(b) {
            // Continue Watching goes on from where it was, as Home's row does; the rest open their page.
            Move::Open(item) if self.tab == 1 => Nav::Push(Box::new(crate::streams::Streams::resume(&item, sv))),
            Move::Open(item) => Nav::Push(Box::new(Detail::new(item, sv))),
            Move::Up => {
                self.on_tabs = Some(self.tab);
                self.grid.rest();
                Nav::Stay
            }
            Move::Left => Nav::Rail,
            Move::Stay => Nav::Stay,
        }
    }

    fn update(&mut self, dt: f32, sv: &Services) -> bool {
        self.grid.update(dt, self.on_tabs.is_none() && !self.on_empty, sv)
    }

    fn pump(&mut self, r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        let mut changed = self.grid.pump(r, sv);
        if let Some(list) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.rx = None;
            self.list = Some(list);
            self.refill = true;
        }
        if let Some(found) = self.pc_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            (self.pc, self.pc_rx) = (found, None);
            changed = true;
        }
        if let Some(list) = self.up_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.up_rx = None;
            self.upcoming = Some(list);
            self.refill |= self.tab == 2;
        }
        if self.refill {
            self.refill = false;
            self.fill(r, sv);
            // With nothing to walk, the focus stays on the tabs.
            if self.grid.is_empty() && self.on_tabs.is_none() && !(self.tab == 0 && self.list.as_ref().is_some_and(|l| l.is_empty())) {
                self.on_tabs = Some(self.tab);
            }
            if self.list.as_ref().is_some_and(|l| l.is_empty()) && self.tab == 0 && self.on_tabs.is_none() {
                self.on_tabs = Some(0);
            }
            changed = true;
        }
        changed
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        let oy = -self.grid.scroll();
        self.grid.draw(r, t, sv);
        t.draw(r, BOLD, px(theme::TITLE, s), LEFT * s, (theme::TITLE_Y + oy) * s, "Library", INK);
        // The tabs (`.seg`): a pill with a hairline edge, the chosen one white.
        let ty = TABS_Y + oy;
        let widths: Vec<f32> = TABS[..self.tabs()].iter().map(|l| t.width(crate::text::MEDIUM, px(18.0, s), l) / s + 42.0).collect();
        let total: f32 = widths.iter().sum::<f32>() + 8.0;
        r.ring(LEFT * s, ty * s, total * s, 51.0 * s, 25.5 * s, (1.0 * s).max(1.0), theme::HAIR);
        let mut x = LEFT + 4.0;
        for (i, (label, w)) in TABS.iter().zip(&widths).enumerate() {
            let on = i == self.tab;
            if on {
                r.rrect(x * s, (ty + 4.0) * s, w * s, 43.0 * s, 21.5 * s, WHITE);
            }
            if self.on_tabs == Some(i) {
                r.ring((x - 4.0) * s, ty * s, (w + 8.0) * s, 51.0 * s, 25.5 * s, 4.0 * s, [255, 255, 255, 89]);
            }
            t.draw(r, crate::text::MEDIUM, px(18.0, s), (x + 21.0) * s, (ty + 4.0 + 10.0 + 18.1) * s, label, if on { BLACK } else if self.on_tabs == Some(i) { INK } else { INK2 });
            crate::point::spot(x * s, (ty + 4.0) * s, w * s, 43.0 * s, crate::point::id(TAB, i as u64));
            x += w;
        }
        // The chosen list's name and its count (`.rowhead`).
        let hy = HEAD_Y + oy;
        let n = self.grid.len();
        if n > 0 {
            let w = t.draw(r, SEMIBOLD, px(26.0, s), LEFT * s, (hy + 26.1) * s, TABS[self.tab], INK) / s;
            let count = format!("{n} TITLE{}", if n == 1 { "" } else { "S" });
            t.draw(r, MONO_WIDE, px(14.0, s), (LEFT + w + 12.0) * s, (hy + 12.0 + 14.1) * s, &count, INK3);
        } else if self.tab == 0 && self.list.as_ref().is_some_and(|l| l.is_empty()) {
            self.draw_empty(r, t, s, hy);
        } else if !self.status.is_empty() {
            t.draw(r, REGULAR, px(19.0, s), LEFT * s, (hy + 30.0) * s, &self.status, INK2);
        }
        if let Some((sheet, _)) = &self.sheet {
            sheet.draw(r, t, s);
        }
    }

    fn close(&mut self, r: &mut Renderer) {
        self.grid.close(r);
    }

    fn holds(&self) -> bool {
        self.sheet.is_none() && self.on_tabs.is_none() && !self.on_empty && self.tab < 2 && self.grid.focused().is_some()
    }

    fn click(&mut self, id: Option<u64>, sv: &Services) -> Nav {
        if let Some((sheet, _)) = &mut self.sheet {
            return match id.filter(|id| crate::point::zone(*id) == crate::sheet::ZONE) {
                Some(id) => {
                    sheet.point(crate::point::n(id));
                    self.sheet_key(Button::Ok, sv)
                }
                None => {
                    self.sheet = None;
                    Nav::Stay
                }
            };
        }
        match id {
            Some(id) => {
                self.hover(id, sv);
                self.key(Button::Ok, sv)
            }
            None => Nav::Stay,
        }
    }

    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        if let Some((sheet, _)) = &mut self.sheet {
            return crate::point::zone(id) == crate::sheet::ZONE && sheet.point(crate::point::n(id));
        }
        let n = crate::point::n(id) as usize;
        match crate::point::zone(id) {
            TAB if n < self.tabs() && self.on_tabs != Some(n) => {
                (self.on_tabs, self.on_empty) = (Some(n), false);
                true
            }
            EMPTY if !self.on_empty => {
                (self.on_tabs, self.on_empty) = (None, true);
                true
            }
            _ if Grid::owns(id) => {
                let changed = self.on_tabs.is_some() || self.on_empty;
                (self.on_tabs, self.on_empty) = (None, false);
                self.grid.point(id) || changed
            }
            _ => false,
        }
    }
}

impl Library {
    fn sheet_key(&mut self, b: Button, sv: &Services) -> Nav {
        let Some((sheet, item)) = &mut self.sheet else { return Nav::Stay };
        let pick = sheet.key(b);
        let item = item.clone();
        let nav = match pick {
            crate::sheet::Pick::Stay => return Nav::Stay,
            crate::sheet::Pick::Closed => Nav::Stay,
            crate::sheet::Pick::Chose(a) if self.tab == 0 => match a {
                LIST_DETAILS => Nav::Push(Box::new(Detail::new(item, sv))),
                LIST_REMOVE => {
                    crate::mylist::set(&sv.agent, &sv.library, &item, false);
                    if let Some(list) = &mut self.list {
                        list.retain(|i| !(i.id == item.id && i.kind == item.kind));
                    }
                    self.refill = true;
                    Nav::Stay
                }
                _ => Nav::Stay,
            },
            crate::sheet::Pick::Chose(a) => {
                let (nav, changed) = crate::home::cw_act(a, &item, sv);
                self.refill |= changed;
                nav
            }
        };
        self.sheet = None;
        nav
    }

    /// How many tabs show: "On your computer" only while a computer shares.
    fn tabs(&self) -> usize {
        if self.pc { TABS.len() } else { TABS.len() - 1 }
    }

    /// The og's empty My List: a bookmark, "Nothing saved yet", how to save, and a way back to Home.
    fn draw_empty(&self, r: &mut Renderer, t: &mut Text, s: f32, y: f32) {
        let cx = 136.0 + 864.0;
        crate::vicon::draw(r, &crate::vicon::LIBRARY, cx * s, (y + 40.0) * s, 34.0 * s, INK2);
        let head = "Nothing saved yet";
        let w = t.width(SEMIBOLD, px(26.0, s), head) / s;
        t.draw(r, SEMIBOLD, px(26.0, s), (cx - w / 2.0) * s, (y + 100.0) * s, head, INK);
        let mut ly = y + 140.0;
        for line in t.wrap(REGULAR, px(19.0, s), "Open any title and press + My List to keep it here. New episodes of saved series show up under Upcoming.", 560.0 * s, 3) {
            let w = t.width(REGULAR, px(19.0, s), &line) / s;
            t.draw(r, REGULAR, px(19.0, s), (cx - w / 2.0) * s, ly * s, &line, INK2);
            ly += 28.0;
        }
        let label = "Browse Home";
        let bw = theme::button_w(t, s, label);
        theme::button(r, t, s, cx - bw / 2.0, ly + 10.0, label, true, self.on_empty, Some(crate::point::id(EMPTY, 0)));
    }
}
