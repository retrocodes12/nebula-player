//! What every screen shares: the 1080p measure, the palette, easing, and the
//! shell that stacks screens (Home at the bottom, then whatever was opened).
use crate::addon::Addon;
use crate::images::Loader;
use crate::render::{Color, Renderer};
pub use crate::sdl::Button;
use crate::text::Text;
use std::sync::Arc;

/// Where content starts, right of the rail (1080p units, like every measure here).
pub const CONTENT_X: f32 = 136.0;
pub const INK_DIM: Color = [255, 255, 255, 184];
pub const INK_FAINT: Color = [255, 255, 255, 115];

/// What a screen may use: the network, the picture workers, the add-ons, the clock.
pub struct Services {
    pub agent: ureq::Agent,
    pub loader: Loader,
    pub addons: Vec<Arc<Addon>>,
    /// Every add-on's manifest has been read: a list of streams can ask them all.
    pub addons_in: bool,
    /// The account's record of where the viewer stopped in each title.
    pub progress: crate::progress::Shared,
    /// The account's My List.
    pub library: crate::progress::Shared,
    /// This profile's settings.
    pub prefs: crate::prefs::Shared,
    /// How subtitles look (the account's `sub_style`, then this device's changes).
    pub sub_style: crate::progress::Shared,
    /// The download-ahead engine (None when it could not start: streams then play directly).
    pub engine: Option<Arc<crate::ahead::Engine>>,
    /// The account's profiles, once its documents have arrived.
    pub profiles: Arc<std::sync::Mutex<Vec<crate::who::Profile>>>,
    /// The watch party this TV is in, if any (it outlives a player: the next episode keeps it).
    pub party: Arc<std::sync::Mutex<Option<crate::party::Party>>>,
    /// Screen pixels per 1080p unit.
    pub s: f32,
    pub w: f32,
    pub h: f32,
    pub now: f32,
    pub frame: u64,
}

/// Lowers the calling thread's priority: work that can wait a moment (decoding pictures, cutting scrub tiles)
/// gives way to the thread that draws the frames. On a TV's four cores, four picture decoders at the drawing
/// thread's own priority took the CPU from it in a burst of posters, and a frame came late. Linux keeps the
/// nice value per thread, so only the caller is lowered.
pub fn background() {
    extern "C" {
        fn setpriority(which: std::ffi::c_int, who: u32, prio: std::ffi::c_int) -> std::ffi::c_int;
    }
    // PRIO_PROCESS with who 0: this thread.
    unsafe {
        setpriority(0, 0, 10);
    }
}

pub enum Nav {
    Stay,
    Push(Box<dyn Screen>),
    /// Close this screen and open another in its place.
    Replace(Box<dyn Screen>),
    /// Close this screen and go back to the one under it.
    Pop,
    /// Close this screen; the account changed, so load Home again from it.
    Reload,
    /// Left went past the page's left edge: the focus goes onto the rail.
    Rail,
    Quit,
}

pub trait Screen {
    fn key(&mut self, b: Button, sv: &Services) -> Nav;
    /// Moves animations on. True while something is still moving.
    fn update(&mut self, dt: f32, sv: &Services) -> bool;
    /// Takes in what arrived (answers, pictures). True when the screen changed.
    fn pump(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) -> bool;
    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services);
    /// Asked once a frame: lets a screen close itself when its work is done.
    fn wants(&mut self, _sv: &Services) -> Nav {
        Nav::Stay
    }
    /// Gives its textures back before the screen is dropped.
    fn close(&mut self, _r: &mut Renderer) {}
    /// Closing this page means Home must load again (the add-ons changed): the rail closes pages without Back.
    fn reload_on_leave(&self) -> bool {
        false
    }
    /// Whether the og's rail shows over this page, and which entry it lights.
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::None
    }
    /// The window is cleared see-through under this screen (a video plays beneath it).
    fn see_through(&self) -> bool {
        false
    }
    /// The remote's pointer came to rest on spot `id` (see `point`): it takes the
    /// focus, without the page scrolling under it. True when the screen changed.
    fn hover(&mut self, _id: u64, _sv: &Services) -> bool {
        false
    }
    /// A click on spot `id`, or on nothing. On a spot it does what OK does there.
    fn click(&mut self, id: Option<u64>, sv: &Services) -> Nav {
        match id {
            Some(id) => {
                self.hover(id, sv);
                self.key(Button::Ok, sv)
            }
            None => Nav::Stay,
        }
    }
    /// The pointer moved, wherever it is (the player wakes its controls). True when the screen changed.
    fn pointed(&mut self, _sv: &Services) -> bool {
        false
    }
    /// The lit thing has actions a held OK opens (`Button::Hold`): OK then waits for its release.
    fn holds(&self) -> bool {
        false
    }
}

#[repr(C)]
struct Tm {
    sec: i32,
    min: i32,
    hour: i32,
    mday: i32,
    mon: i32,
    year: i32,
    wday: i32,
    yday: i32,
    isdst: i32,
    gmtoff: std::ffi::c_long,
    zone: *const std::ffi::c_char,
}

extern "C" {
    fn time(out: *mut std::ffi::c_long) -> std::ffi::c_long;
    fn localtime_r(t: *const std::ffi::c_long, out: *mut Tm) -> *mut Tm;
}

/// The time of day `ahead` seconds from now, as the web player writes it: "11:14 am".
pub fn wall_clock(ahead: i64) -> String {
    let (hour, min) = unsafe {
        let now = time(std::ptr::null_mut()) + ahead as std::ffi::c_long;
        let mut tm: Tm = std::mem::zeroed();
        localtime_r(&now, &mut tm);
        (tm.hour, tm.min)
    };
    twelve_hour(hour, min)
}

/// Today's name here ("Sunday").
pub fn weekday() -> &'static str {
    let tm = unsafe {
        let now = time(std::ptr::null_mut());
        let mut tm: Tm = std::mem::zeroed();
        localtime_r(&now, &mut tm);
        tm
    };
    ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"][tm.wday.clamp(0, 6) as usize]
}

/// Today's date here, as add-ons write dates: "2026-11-29".
pub fn today() -> String {
    date_in(0)
}

/// The date `days` from today (negative: before it), as add-ons write dates.
pub fn date_in(days: i64) -> String {
    let tm = unsafe {
        let now = time(std::ptr::null_mut()) + (days * 86_400) as std::ffi::c_long;
        let mut tm: Tm = std::mem::zeroed();
        localtime_r(&now, &mut tm);
        tm
    };
    format!("{:04}-{:02}-{:02}", tm.year + 1900, tm.mon + 1, tm.mday)
}

/// The time of day of a moment (ms since 1970), here.
pub fn clock_at(ms: f64) -> String {
    let (hour, min) = unsafe {
        let at = (ms / 1000.0) as std::ffi::c_long;
        let mut tm: Tm = std::mem::zeroed();
        localtime_r(&at, &mut tm);
        (tm.hour, tm.min)
    };
    twelve_hour(hour, min)
}

pub fn twelve_hour(hour: i32, min: i32) -> String {
    format!("{}:{:02} {}", if hour % 12 == 0 { 12 } else { hour % 12 }, min, if hour < 12 { "am" } else { "pm" })
}

pub fn px(base: f32, s: f32) -> u16 {
    (base * s).round().max(6.0) as u16
}

/// A critically damped spring, the way fluid interfaces move: it starts gently, never overshoots, and a new
/// target mid-way bends the motion instead of starting it over (held keys glide instead of stepping). `vel`
/// is its speed, kept beside the value; `omega` how quick (11 ≈ there in four tenths of a second).
pub fn spring(value: &mut f32, vel: &mut f32, target: f32, omega: f32, dt: f32) -> bool {
    if (target - *value).abs() < 0.3 && vel.abs() < 6.0 {
        (*value, *vel) = (target, 0.0);
        return false;
    }
    let mut left = dt.clamp(0.0, 0.1);
    while left > 0.0 {
        let h = left.min(1.0 / 240.0);
        let pull = omega * omega * (target - *value) - 2.0 * omega * *vel;
        *vel += pull * h;
        *value += *vel * h;
        left -= h;
    }
    true
}

/// How quick the page's and the lists' movements are (see `spring`).
pub const GLIDE: f32 = 11.0;

/// `ease` for values between 0 and 1.
pub fn ease_unit(value: &mut f32, target: f32, rate: f32, dt: f32) -> bool {
    ease_within(value, target, rate, dt, 0.004)
}

fn ease_within(value: &mut f32, target: f32, rate: f32, dt: f32, near: f32) -> bool {
    let d = target - *value;
    if d.abs() < near {
        *value = target;
        return false;
    }
    *value += d * (1.0 - (-rate * dt).exp());
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_hour_clock() {
        assert_eq!(twelve_hour(0, 5), "12:05 am");
        assert_eq!(twelve_hour(11, 14), "11:14 am");
        assert_eq!(twelve_hour(12, 0), "12:00 pm");
        assert_eq!(twelve_hour(23, 59), "11:59 pm");
    }

    #[test]
    fn the_spring_starts_gently_never_overshoots_and_arrives() {
        let (mut v, mut vel, mut t, mut steps) = (0.0f32, 0.0f32, 0.0f32, Vec::new());
        while spring(&mut v, &mut vel, 500.0, GLIDE, 1.0 / 60.0) {
            assert!(v <= 500.0 + 0.01, "no overshoot: {v}");
            steps.push(v);
            t += 1.0 / 60.0;
            assert!(t < 1.5, "it arrives");
        }
        assert_eq!(v, 500.0);
        // The first frame moves less than the third: a start, not a snap.
        assert!(steps[0] < steps[2] - steps[1], "{:?}", &steps[..3]);
        assert!(t > 0.3 && t < 1.0, "about four tenths to settle: {t}");
    }

    #[test]
    fn the_spring_is_the_same_at_any_frame_rate() {
        let (mut a, mut va, mut b, mut vb) = (0.0, 0.0, 0.0, 0.0);
        for _ in 0..12 {
            spring(&mut a, &mut va, 100.0, GLIDE, 1.0 / 30.0);
        }
        for _ in 0..24 {
            spring(&mut b, &mut vb, 100.0, GLIDE, 1.0 / 60.0);
        }
        assert!((a - b).abs() < 0.5, "{a} vs {b}");
    }
}
