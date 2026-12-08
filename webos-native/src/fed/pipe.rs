//! The television's frame-fed player as this app sees it: the real one, reached
//! through the small bridge library built from `native/feed.cpp`, and a
//! stand-in for a computer that keeps a clock and writes down what it is fed.
use super::payload;
use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io::Write;
use std::sync::Mutex;
use std::time::Instant;

/// The events of the television's player this app acts on (their numbers are the platform's).
pub const FRAME_SHOWN: i32 = 0x0;
pub const ERROR_NUMBER: i32 = 0x12;
pub const ERROR_TEXT: i32 = 0x13;
pub const LOADED: i32 = 0x16;
pub const PLAYING: i32 = 0x1a;
pub const PAUSED: i32 = 0x1b;
pub const ENDED: i32 = 0x1c;

pub enum Took {
    Ok,
    /// No room yet: the same frame is offered again a little later.
    Full,
    Refused(String),
}

pub trait Pipe: Send {
    fn load(&mut self, options: &str) -> bool;
    fn play(&mut self) -> bool;
    fn pause(&mut self) -> bool;
    /// Where the frames that follow begin (milliseconds).
    fn seek(&mut self, ms: u64) -> bool;
    fn feed(&mut self, video: bool, pts: u64, data: &[u8]) -> Took;
    /// Drops what was fed and not yet shown.
    fn flush(&mut self) -> bool;
    /// Nothing more will be fed.
    fn eos(&mut self) -> bool;
    fn rate(&mut self, rate: f64) -> bool;
    /// The player's own word on where it is, in nanoseconds (below zero when it has none).
    fn now(&mut self) -> i64;
    /// What happened since the last call: (kind, number, text).
    fn events(&mut self) -> Vec<(i32, i64, String)>;
}

extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

type Events = Mutex<Vec<(i32, i64, String)>>;
type OnEvent = unsafe extern "C" fn(c_int, i64, *const c_char, *mut c_void);
type Simple = unsafe extern "C" fn(*mut c_void) -> c_int;
type WithText = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;

/// The bridge's calls, found once.
#[derive(Clone, Copy)]
struct Calls {
    open: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    load: unsafe extern "C" fn(*mut c_void, *const c_char, OnEvent, *mut c_void) -> c_int,
    feed: unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_char, c_int) -> c_int,
    play: Simple,
    pause: Simple,
    seek: WithText,
    flush: Simple,
    eos: Simple,
    rate: WithText,
    now: unsafe extern "C" fn(*mut c_void) -> i64,
    close: unsafe extern "C" fn(*mut c_void),
}

/// Loads the bridge from beside the program. The reason it could not be loaded is logged once.
fn calls() -> Option<Calls> {
    static CALLS: std::sync::OnceLock<Option<Calls>> = std::sync::OnceLock::new();
    *CALLS.get_or_init(|| unsafe {
        let dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()))?;
        let path = CString::new(dir.join("lib/libnebulafeed.so").to_string_lossy().as_bytes()).ok()?;
        // Everything is bound now: a television whose player lacks one of the calls is found out here, not mid-film.
        let lib = dlopen(path.as_ptr(), 2);
        if lib.is_null() {
            let why = dlerror();
            crate::log(&format!("fed: the frame-fed player is not available ({})", if why.is_null() { String::new() } else { CStr::from_ptr(why).to_string_lossy().into_owned() }));
            return None;
        }
        unsafe fn sym<T: Copy>(lib: *mut c_void, name: &CStr) -> Option<T> {
            let p = dlsym(lib, name.as_ptr());
            (!p.is_null()).then(|| std::mem::transmute_copy::<*mut c_void, T>(&p))
        }
        Some(Calls { open: sym(lib, c"nf_open")?, load: sym(lib, c"nf_load")?, feed: sym(lib, c"nf_feed")?, play: sym(lib, c"nf_play")?, pause: sym(lib, c"nf_pause")?, seek: sym(lib, c"nf_seek")?, flush: sym(lib, c"nf_flush")?, eos: sym(lib, c"nf_eos")?, rate: sym(lib, c"nf_rate")?, now: sym(lib, c"nf_now")?, close: sym(lib, c"nf_close")? })
    })
}

/// The television's own player. Its events arrive on a thread of its own and wait in `events`.
struct Real {
    calls: Calls,
    handle: *mut c_void,
    /// Never freed: the player may still be telling something while it is being closed.
    events: &'static Events,
}

// The handle is used from the one feeding thread only.
unsafe impl Send for Real {}

unsafe extern "C" fn on_event(kind: c_int, num: i64, text: *const c_char, who: *mut c_void) {
    if who.is_null() {
        return;
    }
    let text = if text.is_null() { String::new() } else { CStr::from_ptr(text).to_string_lossy().into_owned() };
    if let Ok(mut q) = (*(who as *const Events)).lock() {
        q.push((kind, num, text));
    }
}

impl Pipe for Real {
    fn load(&mut self, options: &str) -> bool {
        let Ok(c) = CString::new(options) else { return false };
        unsafe { (self.calls.load)(self.handle, c.as_ptr(), on_event, self.events as *const Events as *mut c_void) == 1 }
    }

    fn play(&mut self) -> bool {
        unsafe { (self.calls.play)(self.handle) == 1 }
    }

    fn pause(&mut self) -> bool {
        unsafe { (self.calls.pause)(self.handle) == 1 }
    }

    fn seek(&mut self, ms: u64) -> bool {
        let c = CString::new(ms.to_string()).unwrap_or_default();
        unsafe { (self.calls.seek)(self.handle, c.as_ptr()) == 1 }
    }

    fn feed(&mut self, video: bool, pts: u64, data: &[u8]) -> Took {
        let Ok(c) = CString::new(payload::frame(data, pts, video)) else { return Took::Refused("bad frame".into()) };
        let mut answer = [0 as c_char; 160];
        unsafe { (self.calls.feed)(self.handle, c.as_ptr(), answer.as_mut_ptr(), answer.len() as c_int) };
        let said = unsafe { CStr::from_ptr(answer.as_ptr()) }.to_string_lossy().into_owned();
        match () {
            _ if said.contains("Ok") => Took::Ok,
            _ if said.contains("BufferFull") => Took::Full,
            _ => Took::Refused(said),
        }
    }

    fn flush(&mut self) -> bool {
        unsafe { (self.calls.flush)(self.handle) == 1 }
    }

    fn eos(&mut self) -> bool {
        unsafe { (self.calls.eos)(self.handle) == 1 }
    }

    fn rate(&mut self, rate: f64) -> bool {
        let c = CString::new(format!("{{\"audioOutput\":{},\"playRate\":{rate}}}", rate <= 2.0)).unwrap_or_default();
        unsafe { (self.calls.rate)(self.handle, c.as_ptr()) == 1 }
    }

    fn now(&mut self) -> i64 {
        unsafe { (self.calls.now)(self.handle) }
    }

    fn events(&mut self) -> Vec<(i32, i64, String)> {
        self.events.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        unsafe { (self.calls.close)(self.handle) }
    }
}

/// A stand-in for a computer (`NEBULA_FEED_FAKE`, its value the speed of its clock): it takes frames
/// while it has room, shows them as its clock passes them, and with `NEBULA_FEED_DUMP=<folder>` writes
/// the two streams there exactly as fed, with a line for every frame.
struct Fake {
    speed: f64,
    /// Fed and not yet shown: (picture?, when shown, bytes).
    waiting: VecDeque<(bool, u64, usize)>,
    /// The clock: where it stood (nanoseconds) at `since`, and whether it runs.
    stood: u64,
    since: Instant,
    playing: bool,
    over: bool,
    told: Vec<(i32, i64, String)>,
    out: Option<(std::fs::File, std::fs::File, std::fs::File)>,
}

impl Fake {
    fn clock(&self) -> u64 {
        self.stood + if self.playing { (self.since.elapsed().as_secs_f64() * self.speed * 1e9) as u64 } else { 0 }
    }

    fn stop_clock(&mut self) {
        (self.stood, self.since) = (self.clock(), Instant::now());
    }

    fn note(&mut self, line: &str) {
        if let Some((_, _, log)) = &mut self.out {
            let _ = writeln!(log, "{line}");
        }
    }
}

impl Pipe for Fake {
    fn load(&mut self, options: &str) -> bool {
        self.note(&format!("load {options}"));
        self.told.push((LOADED, 0, String::new()));
        true
    }

    fn play(&mut self) -> bool {
        self.stop_clock();
        self.playing = true;
        self.told.push((PLAYING, 0, String::new()));
        true
    }

    fn pause(&mut self) -> bool {
        self.stop_clock();
        self.playing = false;
        self.told.push((PAUSED, 0, String::new()));
        true
    }

    fn seek(&mut self, ms: u64) -> bool {
        (self.stood, self.since) = (ms * 1_000_000, Instant::now());
        self.note(&format!("seek {ms}"));
        true
    }

    fn feed(&mut self, video: bool, pts: u64, data: &[u8]) -> Took {
        // The same room the real one is given: eight megabytes of picture, one of sound.
        let held: usize = self.waiting.iter().filter(|w| w.0 == video).map(|w| w.2).sum();
        if held + data.len() > if video { 8 << 20 } else { 1 << 20 } {
            return Took::Full;
        }
        self.waiting.push_back((video, pts, data.len()));
        self.note(&format!("{} {pts} {}", if video { "v" } else { "a" }, data.len()));
        if let Some((v, a, _)) = &mut self.out {
            let _ = if video { v.write_all(data) } else { a.write_all(data) };
        }
        Took::Ok
    }

    fn flush(&mut self) -> bool {
        self.waiting.clear();
        self.over = false;
        self.note("flush");
        true
    }

    fn eos(&mut self) -> bool {
        self.over = true;
        self.note("eos");
        true
    }

    fn rate(&mut self, rate: f64) -> bool {
        self.note(&format!("rate {rate}"));
        true
    }

    fn now(&mut self) -> i64 {
        self.clock() as i64
    }

    fn events(&mut self) -> Vec<(i32, i64, String)> {
        let now = self.clock();
        let before = self.waiting.len();
        let mut shown = None;
        self.waiting.retain(|(video, pts, _)| {
            if *pts <= now && *video {
                shown = Some(shown.map_or(*pts, |s: u64| s.max(*pts)));
            }
            *pts > now
        });
        if let Some(pts) = shown {
            self.told.push((FRAME_SHOWN, pts as i64, String::new()));
        }
        // Out of pictures while more are due: the clock waits, as a real player's does.
        if before > 0 && !self.waiting.iter().any(|w| w.0) && !self.over && self.playing {
            (self.stood, self.since) = (shown.unwrap_or(now).min(now), Instant::now());
        }
        if self.over && self.waiting.is_empty() {
            self.over = false;
            self.told.push((ENDED, 0, String::new()));
        }
        std::mem::take(&mut self.told)
    }
}

/// Whether frames can be fed on this device at all.
pub fn available() -> bool {
    std::env::var_os("NEBULA_FEED_FAKE").is_some() || calls().is_some()
}

/// A player to feed, not yet loaded.
pub fn open(app: &str) -> Option<Box<dyn Pipe>> {
    if let Some(speed) = std::env::var("NEBULA_FEED_FAKE").ok().map(|v| v.parse::<f64>().ok().filter(|s| *s > 0.0).unwrap_or(1.0)) {
        let out = std::env::var_os("NEBULA_FEED_DUMP").map(std::path::PathBuf::from).and_then(|dir| {
            std::fs::create_dir_all(&dir).ok()?;
            Some((std::fs::File::create(dir.join("video.es")).ok()?, std::fs::File::create(dir.join("audio.es")).ok()?, std::fs::File::create(dir.join("feed.log")).ok()?))
        });
        return Some(Box::new(Fake { speed, waiting: VecDeque::new(), stood: 0, since: Instant::now(), playing: false, over: false, told: Vec::new(), out }));
    }
    let calls = calls()?;
    let c = CString::new(app).ok()?;
    let handle = unsafe { (calls.open)(c.as_ptr()) };
    (!handle.is_null()).then(|| Box::new(Real { calls, handle, events: Box::leak(Box::default()) }) as Box<dyn Pipe>)
}
