//! The Magic Remote's pointer, as the web player treats it on a TV: what the
//! pointer rests on takes the focus (only when it really moved, and without
//! scrolling the page under it), a click does what OK does there, and the wheel
//! steps like Up and Down. Screens say where they drew the things the focus can
//! be on; the spot drawn last is the one on top.
use std::cell::RefCell;

#[derive(Clone, Copy, PartialEq, Debug)]
struct Spot {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    id: u64,
}

/// A spot that covers what is under it and is itself nothing (a heading band over a scrolled list).
const COVER: u64 = u64::MAX;

thread_local! {
    static SPOTS: RefCell<Vec<Spot>> = const { RefCell::new(Vec::new()) };
    /// Where the last look was made: a click on a bar needs how far along it landed.
    static AT: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((0.0, 0.0)) };
}

/// A spot's id: which part of the screen (`zone`) and which thing in it (`n`).
pub const fn id(zone: u64, n: u64) -> u64 {
    zone << 40 | (n & 0xFF_FFFF_FFFF)
}

pub const fn zone(id: u64) -> u64 {
    id >> 40
}

pub const fn n(id: u64) -> u64 {
    id & 0xFF_FFFF_FFFF
}

/// Two numbers in one `n` (a row and a column).
pub const fn pair(a: usize, b: usize) -> u64 {
    (a as u64) << 20 | (b as u64 & 0xF_FFFF)
}

pub const fn unpair(n: u64) -> (usize, usize) {
    ((n >> 20) as usize, (n & 0xF_FFFF) as usize)
}

/// Forgets the last frame's spots: the screen is about to be drawn again.
pub fn clear() {
    SPOTS.with(|s| s.borrow_mut().clear());
}

/// Something the focus can be on was drawn here (screen pixels).
pub fn spot(x: f32, y: f32, w: f32, h: f32, id: u64) {
    if w > 0.0 && h > 0.0 {
        SPOTS.with(|s| s.borrow_mut().push(Spot { x, y, w, h, id }));
    }
}

/// Something drawn here hides the spots under it.
pub fn cover(x: f32, y: f32, w: f32, h: f32) {
    spot(x, y, w, h, COVER);
}

/// The whole screen is covered: a panel opened over the page.
pub fn cover_all(w: f32, h: f32) {
    cover(0.0, 0.0, w, h);
}

/// What the pointer is on (screen pixels): the topmost spot there, if it is not a cover.
pub fn hit(x: f32, y: f32) -> Option<u64> {
    AT.with(|a| a.set((x, y)));
    SPOTS.with(|s| s.borrow().iter().rev().find(|p| x >= p.x && y >= p.y && x < p.x + p.w && y < p.y + p.h).map(|p| p.id)).filter(|&id| id != COVER)
}

/// Where the pointer was at the last `hit` (screen pixels).
pub fn at() -> (f32, f32) {
    AT.with(|a| a.get())
}

/// How far along spot `id` (as last drawn) the last `hit` landed, 0 to 1.
pub fn along(id: u64) -> Option<f32> {
    let (x, _) = at();
    SPOTS.with(|s| s.borrow().iter().rev().find(|p| p.id == id).map(|p| ((x - p.x) / p.w).clamp(0.0, 1.0)))
}

/// What the remote did with its pointer since the last frame.
#[derive(Default)]
pub struct Pointer {
    pub x: f32,
    pub y: f32,
    /// The pointer moved to (x, y) and the screen has not been told yet.
    pub moved: bool,
    /// Clicks waiting for the screen, where they were.
    pub clicks: Vec<(f32, f32)>,
    /// Wheel steps waiting: positive = away from the viewer (up).
    pub wheel: i32,
    /// When the wheel last moved the focus (seconds).
    pub wheel_at: f32,
    /// The arrow is on screen (as far as this app made it so).
    pub arrow: bool,
    /// When OK last came as a key and as a click (seconds): one press can come as both.
    ok_at: f64,
    click_at: f64,
    /// Raw events logged so far, per kind (moves, presses, wheel): the first few, for the first TV session.
    logged: [u32; 3],
}

/// One press of OK can reach an app twice while the pointer shows, as a key and
/// as a click. The second within this many seconds of the first is the same press.
const SAME_PRESS: f64 = 0.25;

impl Pointer {
    /// The pointer is at (x, y). Only a real move counts: a remote repeats where it was.
    pub fn moved_to(&mut self, x: f32, y: f32) {
        if (x - self.x).abs() >= 1.0 || (y - self.y).abs() >= 1.0 {
            (self.x, self.y, self.moved) = (x, y, true);
            if !self.arrow {
                self.arrow = true;
                crate::sdl::cursor_visible(true);
            }
        }
    }

    /// A key of the remote was pressed: the arrow goes away until the remote moves again.
    pub fn key_pressed(&mut self) {
        if self.arrow {
            self.arrow = false;
            crate::sdl::cursor_visible(false);
        }
    }

    /// A press of the pointer's button. False when it was the same press as an OK key just seen.
    pub fn pressed(&mut self, x: f32, y: f32, now: f64) -> bool {
        if now - self.ok_at < SAME_PRESS {
            return false;
        }
        self.click_at = now;
        self.moved_to(x, y);
        self.clicks.push((x, y));
        true
    }

    /// OK came as a key. False when it was the same press as a click just seen.
    pub fn ok_key(&mut self, now: f64) -> bool {
        if now - self.click_at < SAME_PRESS {
            return false;
        }
        self.ok_at = now;
        true
    }

    /// True for the first few raw events of each kind, which are worth a line in the log.
    pub fn worth_logging(&mut self, kind: usize) -> bool {
        let n = &mut self.logged[kind.min(2)];
        *n += 1;
        *n <= 4
    }
}

/// Takes a pointer event into `p`. True when it was one (nothing else to do with it).
pub fn take(ev: &crate::sdl::Event, win: &crate::sdl::Window, p: &mut Pointer, now: f64) -> bool {
    use crate::sdl::Mouse;
    let Some(m) = ev.mouse() else { return false };
    let kind = match m {
        Mouse::Move(..) => 0,
        Mouse::Down(..) => 1,
        Mouse::Wheel(_) => 2,
    };
    if p.worth_logging(kind) {
        crate::log(&format!("pointer: {m:?} raw {}", ev.head()));
    }
    match m {
        Mouse::Move(x, y) => {
            if let Some((x, y)) = win.to_pixels(x, y) {
                p.moved_to(x, y);
            }
        }
        // Only the main button: the others are not on a remote, and a mouse's right button is no OK.
        Mouse::Down(1, x, y) => {
            if let Some((x, y)) = win.to_pixels(x, y) {
                p.pressed(x, y, now);
            }
        }
        Mouse::Down(..) => {}
        Mouse::Wheel(dy) => p.wheel += dy.clamp(-3, 3),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spot_drawn_last_is_on_top_and_a_cover_hides_what_is_under_it() {
        clear();
        spot(0.0, 0.0, 100.0, 100.0, id(1, 7));
        spot(50.0, 50.0, 100.0, 100.0, id(2, pair(3, 4)));
        assert_eq!(hit(10.0, 10.0), Some(id(1, 7)));
        assert_eq!(hit(60.0, 60.0), Some(id(2, pair(3, 4))));
        assert_eq!(hit(200.0, 200.0), None);
        cover(0.0, 0.0, 30.0, 30.0);
        assert_eq!(hit(10.0, 10.0), None);
        assert_eq!(hit(40.0, 40.0), Some(id(1, 7)));
        let got = hit(60.0, 60.0).unwrap();
        assert_eq!((zone(got), unpair(n(got))), (2, (3, 4)));
        clear();
        assert_eq!(hit(60.0, 60.0), None);
    }

    #[test]
    fn only_a_real_move_counts() {
        let mut p = Pointer::default();
        p.moved_to(100.0, 100.0);
        assert!(p.moved);
        p.moved = false;
        p.moved_to(100.4, 100.0);
        assert!(!p.moved);
    }

    #[test]
    fn one_press_that_arrives_as_a_key_and_a_click_counts_once() {
        let mut p = Pointer::default();
        assert!(p.ok_key(10.0));
        assert!(!p.pressed(5.0, 5.0, 10.1));
        assert!(p.clicks.is_empty());
        assert!(p.pressed(5.0, 5.0, 11.0));
        assert!(!p.ok_key(11.1));
        assert!(p.ok_key(12.0));
        assert_eq!(p.clicks.len(), 1);
    }
}
