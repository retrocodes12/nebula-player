//! The handful of SDL2 calls this app needs, declared by hand so that no SDL
//! development package is required to build.
#![allow(non_snake_case)]
use std::ffi::{c_char, c_int, c_void, CStr, CString};

pub const INIT_VIDEO: u32 = 0x20;
pub const WINDOWPOS_UNDEFINED: c_int = 0x1FFF_0000;
pub const WINDOW_FULLSCREEN: u32 = 0x1;
pub const WINDOW_OPENGL: u32 = 0x2;
pub const WINDOW_SHOWN: u32 = 0x4;

pub const GL_RED_SIZE: c_int = 0;
pub const GL_GREEN_SIZE: c_int = 1;
pub const GL_BLUE_SIZE: c_int = 2;
pub const GL_ALPHA_SIZE: c_int = 3;
pub const GL_DOUBLEBUFFER: c_int = 5;
pub const GL_DEPTH_SIZE: c_int = 6;
pub const GL_CONTEXT_MAJOR_VERSION: c_int = 17;
pub const GL_CONTEXT_MINOR_VERSION: c_int = 18;
pub const GL_CONTEXT_PROFILE_MASK: c_int = 21;
pub const GL_CONTEXT_PROFILE_ES: c_int = 0x4;

pub const EV_QUIT: u32 = 0x100;
pub const EV_WINDOW: u32 = 0x200;
pub const EV_KEYDOWN: u32 = 0x300;
pub const EV_KEYUP: u32 = 0x301;
pub const EV_MOUSEMOTION: u32 = 0x400;
pub const EV_MOUSEBUTTONDOWN: u32 = 0x401;
pub const EV_MOUSEWHEEL: u32 = 0x403;

/// The webOS remote's pointer appeared (its Magic Remote moved) or went away (an arrow key, or it slept).
pub const SCANCODE_CURSOR_SHOW: i32 = 484;
pub const SCANCODE_CURSOR_HIDE: i32 = 485;

/// What the pointer did. Window coordinates.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mouse {
    Move(i32, i32),
    /// A button went down: which one (1 = the main one), where.
    Down(u8, i32, i32),
    /// The wheel turned: positive = away from the viewer.
    Wheel(i32),
}

/// What a key press means here, whichever device sent it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Button {
    Left,
    Right,
    Up,
    Down,
    Ok,
    /// Back on the remote, Escape or Backspace on a keyboard.
    Back,
    /// The remote's Exit (a long press of Back on a Magic Remote).
    Exit,
    /// OK held down (the web player's 480 ms): opens the lit thing's actions. Sent only to a screen whose `holds` is
    /// true; there a short OK comes on release instead of on the press.
    Hold,
    /// Red on the remote, or 1.
    Red,
    /// Green on the remote, or 0.
    Green,
    /// The TV telling us its pointer appeared or went away, and keys we do not use.
    Other,
}

/// Maps an SDL key to a button. The arrows, OK and the digits are standard on a
/// television too. Back, Exit and the colour keys have codes of their own, and
/// two families of them exist: the SDL in LG's firmware (`SDL_webOS.h`: Back 482,
/// red 486, green 487, Exit 505) and the community SDL-webOS build (Back 367,
/// red 370, green 371, Exit 375). A key with no scancode is read by its symbol.
pub fn button(scancode: i32, sym: i32) -> Button {
    match scancode {
        79 => Button::Right,
        80 => Button::Left,
        81 => Button::Down,
        82 => Button::Up,
        40 | 88 | 158 => Button::Ok,
        41 | 42 | 270 | 482 | 367 => Button::Back,
        505 | 375 => Button::Exit,
        486 | 370 | 30 => Button::Red,
        487 | 371 | 39 => Button::Green,
        _ => match sym {
            0x4000_004F => Button::Right,
            0x4000_0050 => Button::Left,
            0x4000_0051 => Button::Down,
            0x4000_0052 => Button::Up,
            13 | 0x4000_0058 => Button::Ok,
            27 | 8 | 0x4000_010E => Button::Back,
            49 => Button::Red,
            48 => Button::Green,
            _ => Button::Other,
        },
    }
}

/// SDL_Event is a 56-byte union; only the fields read here are decoded.
#[repr(C, align(8))]
pub struct Event(pub [u8; 64]);

impl Event {
    pub fn new() -> Event {
        Event([0; 64])
    }
    pub fn kind(&self) -> u32 {
        u32::from_ne_bytes([self.0[0], self.0[1], self.0[2], self.0[3]])
    }
    fn word(&self, at: usize) -> i32 {
        i32::from_ne_bytes([self.0[at], self.0[at + 1], self.0[at + 2], self.0[at + 3]])
    }

    /// Whether a key-up is OK's. Its layout is the key-down's, but the firmware SDL's state byte reads 0 on a release,
    /// so both places the scancode may be are looked at.
    pub fn is_ok_up(&self) -> bool {
        let ok = |c: i32| matches!(c, 40 | 88 | 158);
        ok(self.word(16)) || ok(self.word(20))
    }

    /// A key event's scancode, symbol and whether it is the auto-repeat of a
    /// held key. Stock SDL2 puts the state byte at 12 and the scancode at 16.
    /// The SDL in LG's firmware carries one more 4-byte field before them
    /// (seen on a webOS Hub TV: the scancode read at 16 was the state byte and
    /// padding), so there the state is at 16 and the scancode at 20. A key-down
    /// tells the two apart: its state byte is 1, and no key has scancode 1.
    pub fn key(&self) -> (i32, i32, bool) {
        let (a, b) = (self.word(16), self.word(20));
        let shifted = self.0[16] == 1 && self.0[17] <= 1 && (0..512).contains(&b) && !(4..512).contains(&a);
        if shifted {
            (b, self.word(24), self.0[17] != 0)
        } else {
            (a, b, self.0[13] != 0)
        }
    }

    /// A pointer event. The mouse events in the webOS SDK's SDL have no webOS
    /// field (only the key and text events do), so they are read where stock SDL2
    /// puts them: motion x, y at 20, 24; a button's index at 16, x, y at 20, 24;
    /// the wheel's y at 20 and its direction (1 = flipped) at 24.
    pub fn mouse(&self) -> Option<Mouse> {
        match self.kind() {
            EV_MOUSEMOTION => Some(Mouse::Move(self.word(20), self.word(24))),
            EV_MOUSEBUTTONDOWN => Some(Mouse::Down(self.0[16], self.word(20), self.word(24))),
            EV_MOUSEWHEEL => {
                let y = self.word(20);
                Some(Mouse::Wheel(if self.word(24) == 1 { -y } else { y }))
            }
            _ => None,
        }
    }

    /// The first bytes, for the log: the first pointer events on a TV show whether the layout guess holds.
    pub fn head(&self) -> String {
        self.0[..32].iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
    }
}

extern "C" {
    fn SDL_Init(flags: u32) -> c_int;
    fn SDL_Quit();
    fn SDL_GetError() -> *const c_char;
    fn SDL_SetHint(name: *const c_char, value: *const c_char) -> c_int;
    fn SDL_GL_SetAttribute(attr: c_int, value: c_int) -> c_int;
    fn SDL_CreateWindow(title: *const c_char, x: c_int, y: c_int, w: c_int, h: c_int, flags: u32) -> *mut c_void;
    fn SDL_GL_CreateContext(window: *mut c_void) -> *mut c_void;
    fn SDL_GL_SetSwapInterval(interval: c_int) -> c_int;
    fn SDL_GL_GetDrawableSize(window: *mut c_void, w: *mut c_int, h: *mut c_int);
    fn SDL_GL_SwapWindow(window: *mut c_void);
    fn SDL_PollEvent(event: *mut Event) -> c_int;
    fn SDL_WaitEventTimeout(event: *mut Event, timeout: c_int) -> c_int;
    fn SDL_GetWindowSize(window: *mut c_void, w: *mut c_int, h: *mut c_int);
}

/// Shows or hides the Magic Remote's arrow (LG's SDL only; elsewhere nothing happens). The TV's own screens
/// hide it at the first press of an arrow key and bring it back when the remote moves.
pub fn cursor_visible(on: bool) {
    use std::sync::OnceLock;
    type Vis = unsafe extern "C" fn(c_int) -> c_int;
    static F: OnceLock<Option<Vis>> = OnceLock::new();
    extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
    let f = F.get_or_init(|| unsafe {
        let p = dlsym(std::ptr::null_mut(), c"SDL_webOSCursorVisibility".as_ptr());
        (!p.is_null()).then(|| std::mem::transmute::<*mut c_void, Vis>(p))
    });
    if let Some(f) = f {
        unsafe {
            f(on as c_int);
        }
    }
}

pub fn error() -> String {
    unsafe { CStr::from_ptr(SDL_GetError()).to_string_lossy().into_owned() }
}

pub fn hint(name: &str, value: &str) {
    let (n, v) = (CString::new(name).unwrap(), CString::new(value).unwrap());
    unsafe {
        SDL_SetHint(n.as_ptr(), v.as_ptr());
    }
}

pub struct Window {
    raw: *mut c_void,
    pub w: i32,
    pub h: i32,
    /// Whether the driver agreed to wait for the display between frames.
    pub vsync: bool,
    /// Drawn pixels per window unit (the pointer is told in window units).
    pub k: (f32, f32),
}

impl Window {
    /// Opens a GLES2 window. `size` None = the whole screen (a television), at
    /// 1920x1080 unless `full` asks for another size.
    pub fn open(title: &str, size: Option<(i32, i32)>, full: Option<(i32, i32)>) -> Result<Window, String> {
        unsafe {
            // LG's firmware SDL tells the TV about the app only when asked to, and a
            // native app the TV does not know gets no remote keys. The name of
            // the hint differs between the firmware's SDL and the community build.
            hint("SDL_HINT_WEBOS_REGISTER_APP", "1");
            hint("SDL_WEBOS_REGISTER_APP", "1");
            // Let the app, not the system, see the remote's Back and Exit keys.
            hint("SDL_WEBOS_ACCESS_POLICY_KEYS_BACK", "true");
            hint("SDL_WEBOS_ACCESS_POLICY_KEYS_EXIT", "true");
            // The Magic Remote's arrow goes to sleep after a few still seconds, as on the TV's own screens.
            hint("SDL_WEBOS_CURSOR_SLEEP_TIME", "4000");
            hint("SDL_VIDEO_X11_NET_WM_BYPASS_COMPOSITOR", "0");
            if SDL_Init(INIT_VIDEO) != 0 {
                return Err(format!("SDL_Init: {}", error()));
            }
            SDL_GL_SetAttribute(GL_CONTEXT_PROFILE_MASK, GL_CONTEXT_PROFILE_ES);
            SDL_GL_SetAttribute(GL_CONTEXT_MAJOR_VERSION, 2);
            SDL_GL_SetAttribute(GL_CONTEXT_MINOR_VERSION, 0);
            SDL_GL_SetAttribute(GL_RED_SIZE, 8);
            SDL_GL_SetAttribute(GL_GREEN_SIZE, 8);
            SDL_GL_SetAttribute(GL_BLUE_SIZE, 8);
            SDL_GL_SetAttribute(GL_ALPHA_SIZE, 8);
            SDL_GL_SetAttribute(GL_DEPTH_SIZE, 0);
            SDL_GL_SetAttribute(GL_DOUBLEBUFFER, 1);
            let t = CString::new(title).unwrap();
            let (w, h, flags) = match size {
                Some((w, h)) => (w, h, WINDOW_OPENGL | WINDOW_SHOWN),
                None => {
                    let (w, h) = full.unwrap_or((1920, 1080));
                    (w, h, WINDOW_OPENGL | WINDOW_SHOWN | WINDOW_FULLSCREEN)
                }
            };
            let raw = SDL_CreateWindow(t.as_ptr(), WINDOWPOS_UNDEFINED, WINDOWPOS_UNDEFINED, w, h, flags);
            if raw.is_null() {
                return Err(format!("SDL_CreateWindow: {}", error()));
            }
            if SDL_GL_CreateContext(raw).is_null() {
                return Err(format!("SDL_GL_CreateContext: {}", error()));
            }
            let vsync = SDL_GL_SetSwapInterval(1) == 0;
            // The Magic Remote's pointer is left to the TV (forcing it on kept it on screen for good, his TV 11-26).
            let (mut dw, mut dh) = (0, 0);
            SDL_GL_GetDrawableSize(raw, &mut dw, &mut dh);
            let (mut ww, mut wh) = (0, 0);
            SDL_GetWindowSize(raw, &mut ww, &mut wh);
            let (w, h) = (dw.max(1), dh.max(1));
            let k = (w as f32 / ww.max(1) as f32, h as f32 / wh.max(1) as f32);
            Ok(Window { raw, w, h, vsync, k })
        }
    }

    /// A pointer position in drawn pixels, or None when it lies outside the window.
    pub fn to_pixels(&self, x: i32, y: i32) -> Option<(f32, f32)> {
        let (px, py) = (x as f32 * self.k.0, y as f32 * self.k.1);
        (px >= 0.0 && py >= 0.0 && px < self.w as f32 && py < self.h as f32).then_some((px, py))
    }

    pub fn swap(&self) {
        unsafe { SDL_GL_SwapWindow(self.raw) }
    }

    /// The next waiting event, without blocking.
    pub fn poll(&self, ev: &mut Event) -> bool {
        unsafe { SDL_PollEvent(ev) == 1 }
    }

    /// Sleeps until an event arrives or `ms` pass: an idle screen costs nothing.
    pub fn wait(&self, ev: &mut Event, ms: i32) -> bool {
        unsafe { SDL_WaitEventTimeout(ev, ms) == 1 }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe { SDL_Quit() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_and_ok_are_the_same_on_a_keyboard_and_a_remote() {
        assert_eq!(button(79, 0), Button::Right);
        assert_eq!(button(80, 0), Button::Left);
        assert_eq!(button(81, 0), Button::Down);
        assert_eq!(button(82, 0), Button::Up);
        assert_eq!(button(40, 13), Button::Ok);
    }

    #[test]
    fn back_exit_and_colours_in_both_code_families() {
        for back in [482, 367, 270, 41, 42] {
            assert_eq!(button(back, 0), Button::Back);
        }
        assert_eq!((button(505, 0), button(375, 0)), (Button::Exit, Button::Exit));
        assert_eq!((button(486, 0), button(370, 0), button(30, 49)), (Button::Red, Button::Red, Button::Red));
        assert_eq!((button(487, 0), button(371, 0), button(39, 48)), (Button::Green, Button::Green, Button::Green));
    }

    #[test]
    fn a_key_without_a_scancode_is_read_by_its_symbol() {
        assert_eq!(button(0, 0x4000_004F), Button::Right);
        assert_eq!(button(0, 0x4000_0052), Button::Up);
        assert_eq!(button(0, 13), Button::Ok);
        assert_eq!(button(0, 27), Button::Back);
    }

    fn key_down(layout_shift: usize, scancode: i32, sym: i32, repeat: u8, junk: [u8; 2]) -> Event {
        let mut e = Event::new();
        e.0[0..4].copy_from_slice(&EV_KEYDOWN.to_ne_bytes());
        let at = 12 + layout_shift;
        e.0[at] = 1; // pressed
        e.0[at + 1] = repeat;
        e.0[at + 2..at + 4].copy_from_slice(&junk);
        e.0[at + 4..at + 8].copy_from_slice(&scancode.to_ne_bytes());
        e.0[at + 8..at + 12].copy_from_slice(&sym.to_ne_bytes());
        e
    }

    #[test]
    fn stock_sdl_key_events_are_read() {
        assert_eq!(key_down(0, 79, 0x4000_004F, 0, [0, 0]).key(), (79, 0x4000_004F, false));
        assert_eq!(key_down(0, 40, 13, 1, [0, 0]).key(), (40, 13, true));
        assert_eq!(key_down(0, 482, 0, 0, [0, 0]).key(), (482, 0, false));
        // Scancode 257 has 1, 1 in its low bytes like a shifted event, but its symbol is no scancode.
        assert_eq!(key_down(0, 257, 0x4000_0101, 0, [0, 0]).key(), (257, 0x4000_0101, false));
    }

    #[test]
    fn lg_firmware_key_events_are_read_four_bytes_on() {
        // The padding after the state byte is not cleared there: 0xC6 0xFF were seen on the TV.
        assert_eq!(key_down(4, 79, 0x4000_004F, 0, [0xC6, 0xFF]).key(), (79, 0x4000_004F, false));
        assert_eq!(key_down(4, 81, 0x4000_0051, 1, [0xC6, 0xFF]).key(), (81, 0x4000_0051, true));
        assert_eq!(key_down(4, 482, 0, 0, [0, 0]).key(), (482, 0, false));
        assert_eq!(key_down(4, 0, 13, 0, [0x12, 0x34]).key(), (0, 13, false));
    }

    fn mouse_event(kind: u32, fill: &[(usize, i32)]) -> Event {
        let mut e = Event::new();
        e.0[0..4].copy_from_slice(&kind.to_ne_bytes());
        for &(at, v) in fill {
            e.0[at..at + 4].copy_from_slice(&v.to_ne_bytes());
        }
        e
    }

    #[test]
    fn pointer_events_are_read_where_stock_sdl_puts_them() {
        assert_eq!(mouse_event(EV_MOUSEMOTION, &[(8, 1), (20, 960), (24, 540), (28, -3)]).mouse(), Some(Mouse::Move(960, 540)));
        let mut down = mouse_event(EV_MOUSEBUTTONDOWN, &[(8, 1), (20, 100), (24, 200)]);
        (down.0[16], down.0[17], down.0[18]) = (1, 1, 1);
        assert_eq!(down.mouse(), Some(Mouse::Down(1, 100, 200)));
        assert_eq!(mouse_event(EV_MOUSEWHEEL, &[(20, -1), (24, 0)]).mouse(), Some(Mouse::Wheel(-1)));
        assert_eq!(mouse_event(EV_MOUSEWHEEL, &[(20, -1), (24, 1)]).mouse(), Some(Mouse::Wheel(1)));
        assert_eq!(key_down(0, 79, 0x4000_004F, 0, [0, 0]).mouse(), None);
    }

    #[test]
    fn pointer_notices_and_unknown_keys_do_nothing() {
        assert_eq!(button(484, 0), Button::Other); // pointer shown
        assert_eq!(button(485, 0), Button::Other); // pointer hidden
        assert_eq!(button(4, 97), Button::Other); // the letter A
    }
}
