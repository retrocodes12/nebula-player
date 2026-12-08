//! The app's shell: Home at the bottom, opened screens stacked over it. Keys
//! go to the top screen; Back closes it.
use crate::home::Home;
use crate::rail::{Entry, Me, Rail, RailMove, Tab};
use crate::render::Renderer;
use crate::text::Text;
use crate::ui::{Button, Nav, Screen, Services};

/// The least time between two steps the wheel makes (seconds).
const WHEEL_GAP: f32 = 0.28;
/// The rail's pointer spots.
const RAIL_ZONE: u64 = 60;
/// How far (1080p units) the pointer must move after a key before it takes the focus again.
const JITTER: f32 = 40.0;

pub struct App {
    pub sv: Services,
    pub home: Home,
    stack: Vec<Box<dyn Screen>>,
    pub quit: bool,
    /// The account changed: Home's add-ons must be loaded again.
    pub reload: bool,
    /// Home is kept dark at launch while it is not yet known whether the launch asks who is watching
    /// (a flash of Home before the picker otherwise). Let go after `HOLD_AT_MOST` seconds whatever happens.
    pub hold: bool,
    /// The og's rail, over every page that shows it (`Screen::tab`).
    pub rail: Rail,
    /// The profile at the rail's top.
    pub me: Me,
    /// Where the remote's pointer was last, and where it was when a key or a wheel notch last moved the focus: until
    /// the pointer moves away from there, it does not take the focus back (a hand holding the Magic Remote still
    /// sends small moves, and each one put the focus on the row under the pointer, so the wheel could not scroll).
    pointer_at: (f32, f32),
    hover_from: Option<(f32, f32)>,
    /// Its picture's name, as `me.face` was made from it.
    me_pic: String,
    /// Until when Home says a newer Nebula Beta is out (said once a launch).
    update_until: Option<f32>,
    /// The schedule look-up for the rail's Guide, while it runs.
    guide_scan: Option<std::sync::mpsc::Receiver<bool>>,
    guide_asked: bool,
}

const HOLD_AT_MOST: f32 = 8.0;

impl App {
    pub fn new(sv: Services, home: Home) -> App {
        App { sv, home, stack: Vec::new(), quit: false, reload: false, hold: false, rail: Rail::default(), me: Me::default(), pointer_at: (-1.0, -1.0), hover_from: None, me_pic: String::new(), guide_scan: None, guide_asked: false, update_until: None }
    }

    /// The page under the remote has actions on a held OK (the rail has none).
    pub fn holds(&self) -> bool {
        self.rail.focus.is_none() && self.stack.last().map_or_else(|| self.home.holds(), |top| top.holds())
    }

    /// Home is what the viewer sees (nothing is open over it).
    pub fn on_home(&self) -> bool {
        self.stack.is_empty()
    }

    pub fn push(&mut self, screen: Box<dyn Screen>) {
        self.stack.push(screen);
    }

    /// The page on top, and the entry the rail lights for it (None: no rail there).
    fn lit(&self) -> Option<Entry> {
        for screen in self.stack.iter().rev() {
            match screen.tab() {
                Tab::None => return None,
                Tab::Here(e) => return Some(e),
                Tab::Inherit => {}
            }
        }
        Some(Entry::Home)
    }

    /// An entry of the rail was chosen: back to Home, then that page over it.
    fn open_entry(&mut self, e: Entry, r: &mut Renderer) {
        if e == Entry::Who {
            self.stack.push(Box::new(crate::who::Who::new(&self.sv)));
            return;
        }
        if self.lit() == Some(e) && e != Entry::Home {
            return;
        }
        while let Some(mut closed) = self.stack.pop() {
            self.reload |= closed.reload_on_leave();
            closed.close(r);
        }
        let sv = &self.sv;
        let page: Box<dyn Screen> = match e {
            Entry::Guide => Box::new(crate::guide::Guide::new(sv)),
            Entry::Search => Box::new(crate::search::Search::new(sv)),
            Entry::Library => Box::new(crate::library::Library::new(sv)),
            Entry::Addons => Box::new(crate::addons::Addons::new(sv)),
            Entry::Settings => Box::new(crate::settings::Settings::new(sv)),
            Entry::Home | Entry::Who => return self.back_home(r),
        };
        self.stack.push(page);
    }

    /// The profile watching now, for the rail's top (read every two seconds: a switch shows at once enough).
    fn who_is_here(&mut self) {
        let (id, _) = crate::account::viewer();
        let list = self.sv.profiles.lock().map(|l| l.clone()).unwrap_or_default();
        let p = list.iter().find(|p| p.id == id).or(list.first());
        let (name, color, pic) = p.map_or(("You".to_string(), [99, 99, 102, 255], String::new()), |p| (p.name.clone(), p.color, p.pic.clone()));
        if pic != self.me_pic {
            self.me_pic = pic;
            self.me.face = u32::MAX; // made again at the next draw
        }
        (self.me.name, self.me.color) = (name, color);
    }

    /// Asks the schedule look-up again (the add-ons changed).
    pub fn rescan_guide(&mut self) {
        self.guide_asked = false;
    }

    /// Home is on screen again: what was just watched belongs in Continue Watching.
    fn back_home(&mut self, r: &mut Renderer) {
        let doc = self.sv.progress.lock().map(|d| d.to_string()).unwrap_or_default();
        if doc.len() > 2 {
            self.home.set_continue(r, crate::account::continue_watching(&doc));
        }
    }

    pub fn button(&mut self, b: Button, r: &mut Renderer) {
        // What was drawn may no longer be where it was: no pointer look until the next frame is drawn.
        crate::point::clear();
        self.hover_from = Some(self.pointer_at);
        if self.rail.focus.is_some() {
            match self.rail.key(b) {
                RailMove::Open(e) => self.open_entry(e, r),
                RailMove::Leave | RailMove::Stay => {}
            }
            return;
        }
        let nav = match self.stack.last_mut() {
            Some(top) => top.key(b, &self.sv),
            None => self.home.press(b, &self.sv),
        };
        self.go(nav, r);
    }

    /// What the remote's pointer did since the last frame. True when the screen changed.
    pub fn pointer(&mut self, p: &mut crate::point::Pointer, r: &mut Renderer) -> bool {
        let mut changed = false;
        let sv = &self.sv;
        let top: &mut dyn Screen = match self.stack.last_mut() {
            Some(top) => top.as_mut(),
            None => &mut self.home,
        };
        // A small move after a key or a wheel notch is the hand, not a choice: it does not take the focus.
        let still = |from: Option<(f32, f32)>| from.is_some_and(|(x, y)| (p.x - x).hypot(p.y - y) < JITTER * sv.s);
        if p.moved && still(self.hover_from) {
            p.moved = false;
            changed |= top.pointed(sv);
        }
        if p.moved {
            p.moved = false;
            (self.pointer_at, self.hover_from) = ((p.x, p.y), None);
            changed |= top.pointed(sv);
            match crate::point::hit(p.x, p.y) {
                // Resting on the rail opens it there; leaving it closes it.
                Some(id) if crate::point::zone(id) == RAIL_ZONE => {
                    let at = Some(crate::point::n(id) as usize);
                    if self.rail.focus != at {
                        self.rail.focus = at;
                        changed = true;
                    }
                }
                hit => {
                    if self.rail.focus.take().is_some() {
                        changed = true;
                    }
                    if let Some(id) = hit {
                        changed |= top.hover(id, sv);
                    }
                }
            }
        }
        // The wheel steps like Up and Down (it does not move the focus to what then lies under the pointer), one
        // row at a time: a quick turn sends a notch every 20 to 90 ms and each one taken as a row flew the page past
        // the viewer. One step per WHEEL_GAP; the notches in between are let go.
        if p.wheel != 0 {
            let up = p.wheel > 0;
            p.wheel = 0;
            if self.sv.now - p.wheel_at >= WHEEL_GAP || self.sv.now < p.wheel_at {
                p.wheel_at = self.sv.now;
                self.button(if up { Button::Up } else { Button::Down }, r);
                changed = true;
            }
        }
        for (x, y) in std::mem::take(&mut p.clicks) {
            let id = crate::point::hit(x, y);
            if let Some(id) = id.filter(|id| crate::point::zone(*id) == RAIL_ZONE) {
                self.rail.focus = Some(crate::point::n(id) as usize);
                self.button(Button::Ok, r);
                crate::point::clear();
                changed = true;
                continue;
            }
            let nav = match self.stack.last_mut() {
                Some(top) => top.click(id, &self.sv),
                None => self.home.click(id, &self.sv),
            };
            self.go(nav, r);
            crate::point::clear();
            changed = true;
        }
        changed
    }

    fn go(&mut self, nav: Nav, r: &mut Renderer) {
        if !matches!(nav, Nav::Stay) {
            crate::point::clear(); // another screen: the spots drawn were the last one's
        }
        match nav {
            Nav::Stay => {}
            Nav::Push(screen) => self.stack.push(screen),
            Nav::Replace(screen) => {
                if let Some(mut closed) = self.stack.pop() {
                    closed.close(r);
                }
                self.stack.push(screen);
            }
            // Development: `NEBULA_NO_QUIT=1` keeps a random walk inside the app.
            Nav::Quit => self.quit = std::env::var_os("NEBULA_NO_QUIT").is_none(),
            Nav::Rail => {
                if let Some(lit) = self.lit() {
                    self.rail.enter(lit);
                }
            }
            Nav::Pop | Nav::Reload => {
                self.reload |= matches!(nav, Nav::Reload);
                match self.stack.pop() {
                    Some(mut closed) => closed.close(r),
                    None => self.quit = true,
                }
                // Back on Home: what was just watched belongs in Continue Watching.
                if self.stack.is_empty() && !matches!(nav, Nav::Reload) {
                    self.back_home(r);
                }
            }
        }
    }

    /// Advances the clock and the screen on top. True while it is still moving.
    pub fn update(&mut self, dt: f32, now: f32) -> bool {
        self.sv.now = now;
        self.sv.frame += 1;
        self.sv.loader.tick();
        if self.lit().is_none() {
            self.rail.focus = None;
        }
        // After Home's own first rows (the look-up reads catalogs too, and a TV has little to spare at launch).
        if self.sv.addons_in && !self.guide_asked && self.sv.now > 10.0 {
            self.guide_asked = true;
            self.guide_scan = Some(crate::guide::scan(&self.sv));
        }
        if let Some(found) = self.guide_scan.as_ref().and_then(|rx| rx.try_recv().ok()) {
            // An open rail keeps its entry when Guide comes or goes above it.
            if let Some(at) = self.rail.focus.filter(|at| *at >= 2 && found != self.rail.guide) {
                self.rail.focus = Some(if found { at + 1 } else { at - 1 });
            }
            self.rail.guide = found;
            self.guide_scan = None;
        }
        if self.sv.frame % 120 == 1 {
            self.who_is_here();
        }
        let rail = self.rail.update(dt);
        let page = match self.stack.last_mut() {
            Some(top) => top.update(dt, &self.sv),
            None => Screen::update(&mut self.home, dt, &self.sv),
        };
        rail || page
    }

    pub fn pump(&mut self, r: &mut Renderer, t: &mut Text) -> bool {
        let Some(top) = self.stack.last_mut() else { return Screen::pump(&mut self.home, r, t, &self.sv) };
        let changed = top.pump(r, t, &self.sv);
        let nav = top.wants(&self.sv);
        let moved = !matches!(nav, Nav::Stay);
        self.go(nav, r);
        changed || moved
    }

    pub fn draw(&mut self, r: &mut Renderer, t: &mut Text) {
        crate::point::clear();
        self.home.rail_open = self.rail.focus.is_some();
        crate::theme::set_accent(&crate::prefs::text(&self.sv.prefs, "accent"));
        match self.stack.last_mut() {
            Some(top) => top.draw(r, t, &self.sv),
            None if self.hold && self.sv.now < HOLD_AT_MOST => {}
            None => Screen::draw(&mut self.home, r, t, &self.sv),
        }
        if self.hold && self.stack.is_empty() && self.sv.now < HOLD_AT_MOST {
            return;
        }
        if let Some(lit) = self.lit() {
            if self.me.face == u32::MAX {
                let size = (32.0 * 0.62 * self.sv.s) as usize;
                self.me.face = crate::who_pics::path(&self.me_pic).map_or(0, |d| r.texture(size as i32, size as i32, crate::gl::ALPHA, Some(&crate::svg::fill(d, 24.0, size))));
            }
            self.rail.draw(r, t, self.sv.s, lit, &self.me, RAIL_ZONE);
        }
        // A newer Nebula Beta in the feed: Home says so for a while, once (About keeps saying it).
        if let Some(v) = crate::update::newer() {
            if self.update_until.is_none() && self.stack.is_empty() && !self.hold {
                self.update_until = Some(self.sv.now + 15.0);
            }
            if self.update_until.is_some_and(|until| self.sv.now < until) && self.stack.is_empty() {
                crate::theme::toast(r, t, self.sv.s, &crate::update::words(&v));
            }
        }
    }

    /// Frames are wanted while the update notice shows.
    pub fn noticing(&self) -> bool {
        crate::update::newer().is_some() && self.update_until.is_none_or(|until| self.sv.now < until + 0.1)
    }


    /// What the frame is cleared to: Home's charcoal, black under other screens, nothing under a playing video.
    pub fn ground(&self) -> [f32; 4] {
        if self.see_through() {
            return [0.0; 4];
        }
        let home = self.stack.is_empty() && !(self.hold && self.sv.now < HOLD_AT_MOST);
        let c = if home { crate::home::BG } else { crate::render::BLACK };
        [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0]
    }

    pub fn see_through(&self) -> bool {
        self.stack.last().is_some_and(|s| s.see_through())
    }
}
