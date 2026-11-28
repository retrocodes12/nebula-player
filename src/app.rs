//! The app's shell: Home at the bottom, opened screens stacked over it. Keys
//! go to the top screen; Back closes it.
use crate::home::Home;
use crate::render::Renderer;
use crate::text::Text;
use crate::ui::{Button, Nav, Screen, Services};

/// The least time between two steps the wheel makes (seconds).
const WHEEL_GAP: f32 = 0.28;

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
}

const HOLD_AT_MOST: f32 = 8.0;

impl App {
    pub fn new(sv: Services, home: Home) -> App {
        App { sv, home, stack: Vec::new(), quit: false, reload: false, hold: false }
    }

    /// Home is what the viewer sees (nothing is open over it).
    pub fn on_home(&self) -> bool {
        self.stack.is_empty()
    }

    pub fn push(&mut self, screen: Box<dyn Screen>) {
        self.stack.push(screen);
    }

    pub fn button(&mut self, b: Button, r: &mut Renderer) {
        // What was drawn may no longer be where it was: no pointer look until the next frame is drawn.
        crate::point::clear();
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
        if p.moved {
            p.moved = false;
            changed |= top.pointed(sv);
            if let Some(id) = crate::point::hit(p.x, p.y) {
                changed |= top.hover(id, sv);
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
            Nav::Pop | Nav::Reload => {
                self.reload |= matches!(nav, Nav::Reload);
                match self.stack.pop() {
                    Some(mut closed) => closed.close(r),
                    None => self.quit = true,
                }
                // Back on Home: what was just watched belongs in Continue Watching.
                if self.stack.is_empty() && !matches!(nav, Nav::Reload) {
                    let doc = self.sv.progress.lock().map(|d| d.to_string()).unwrap_or_default();
                    if doc.len() > 2 {
                        self.home.set_continue(r, crate::account::continue_watching(&doc));
                    }
                }
            }
        }
    }

    /// Advances the clock and the screen on top. True while it is still moving.
    pub fn update(&mut self, dt: f32, now: f32) -> bool {
        self.sv.now = now;
        self.sv.frame += 1;
        self.sv.loader.tick();
        match self.stack.last_mut() {
            Some(top) => top.update(dt, &self.sv),
            None => Screen::update(&mut self.home, dt, &self.sv),
        }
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
        crate::theme::set_accent(&crate::prefs::text(&self.sv.prefs, "accent"));
        match self.stack.last_mut() {
            Some(top) => top.draw(r, t, &self.sv),
            None if self.hold && self.sv.now < HOLD_AT_MOST => {}
            None => Screen::draw(&mut self.home, r, t, &self.sv),
        }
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
