//! A DASH stream played the way a browser plays one on this television: the
//! app reads the manifest, fetches and decrypts the pieces (`crate::dash`),
//! and hands picture and sound to the television's decoders frame by frame,
//! each with its time. Nothing is joined into a file for the TV's own reader.
mod payload;
mod pipe;

use crate::dash::frames::Frames;
use crate::dash::{Info, Session};
use crate::media::Event;
use pipe::{Pipe, Took};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How far past what is on screen frames are handed over (nanoseconds). The rest waits in this app's
/// own reserve, where a jump can drop it at once and where it costs the television nothing.
const AHEAD: u64 = 3_000_000_000;
/// How long the television may take to say it has loaded, and then to show a first picture.
const PATIENCE: f64 = 20.0;

/// Set when the television's player took frames and showed nothing: not tried again in this run.
static GAVE_UP: AtomicBool = AtomicBool::new(false);

/// This run was started with the other way asked for (`--joined`, or `"joined": true` in the launch).
pub fn set_joined(on: bool) {
    GAVE_UP.fetch_or(on, Ordering::Relaxed);
}

/// Whether a DASH stream should be played this way here: the player is there, it has not failed
/// before in this run, and the device was not told to play the other way (`dash` = `joined`).
pub fn wanted() -> bool {
    !GAVE_UP.load(Ordering::Relaxed) && crate::account::device("dash") != "joined" && !refused_here() && pipe::available()
}

/// The TV's player refused a stream fed this way with an error of its own (his LG: "601 Resource Allocation
/// Error" at every load) before ever showing a picture: kept on this TV for this version of the app, so every
/// launch's first DASH or sports stream no longer pays for a try that cannot work (fetch, load, refusal, unload,
/// then everything again the joined way). A new version tries once more.
const REFUSED: &str = "fed_refused";

fn refused_here() -> bool {
    crate::account::device(REFUSED) == env!("CARGO_PKG_VERSION")
}

fn remember_refusal() {
    crate::account::set_device(REFUSED, env!("CARGO_PKG_VERSION"));
}

enum Cmd {
    Play,
    Pause,
    Seek(i64),
    Rate(f64),
    Close,
}

/// A playback fed frame by frame. The feeding runs on a thread of its own.
pub struct Fed {
    cmd: Sender<Cmd>,
    events: Receiver<Event>,
    done: Receiver<()>,
}

impl Fed {
    /// Starts playing the frames `session` makes into the video layer `window`.
    pub fn open(session: &Session, window: &str) -> Option<Fed> {
        let frames = session.frames.clone()?;
        let pipe = pipe::open(&crate::media::app_id())?;
        let (cmd, orders) = channel();
        let (tx, events) = channel();
        let (done_tx, done) = channel();
        let mut feeder = Feeder {
            pipe,
            frames,
            info: session.info.clone(),
            shape: session.shape.clone(),
            status: session.status.clone(),
            jump: session.seek.clone(),
            window: window.to_string(),
            tx,
            stage: Stage::Waiting,
            base: 0,
            live: false,
            fresh: true,
            need_key: true,
            origin: 0,
            shown: None,
            shown_at: Instant::now(),
            fed_since: None,
            fed_to: 0,
            count: (0, 0),
            paused: false,
            eos: false,
            stalled: false,
            playing_due: false,
            ever_shown: false,
            refused: 0,
            seen: Vec::new(),
            told_at: Instant::now(),
            asked_at: Instant::now(),
            asked: 0,
        };
        std::thread::spawn(move || {
            feeder.run(&orders);
            // The television's player is let go here, before anyone is told the thread is over.
            drop(feeder);
            let _ = done_tx.send(());
        });
        Some(Fed { cmd, events, done })
    }

    pub fn poll(&mut self) -> Vec<Event> {
        self.events.try_iter().collect()
    }

    pub fn play(&self) {
        let _ = self.cmd.send(Cmd::Play);
    }

    pub fn pause(&self) {
        let _ = self.cmd.send(Cmd::Pause);
    }

    pub fn seek(&self, ms: i64) {
        let _ = self.cmd.send(Cmd::Seek(ms));
    }

    pub fn set_rate(&self, rate: f64) {
        let _ = self.cmd.send(Cmd::Rate(rate));
    }

    /// Ends the playback and waits for the TV's player to be let go (it has one decoder: nothing else
    /// may be opened before). Asking twice does no harm.
    pub fn close(&self) {
        if self.cmd.send(Cmd::Close).is_ok() {
            let _ = self.done.recv_timeout(Duration::from_secs(4));
        }
    }
}

impl Drop for Fed {
    fn drop(&mut self) {
        self.close();
    }
}

enum Stage {
    /// The stream's first frames have not been made yet.
    Waiting,
    /// The television was told what is coming and has not answered.
    Loading(Instant),
    Running,
    Dead,
}

struct Feeder {
    pipe: Box<dyn Pipe>,
    frames: Arc<Frames>,
    info: Arc<Mutex<Option<Info>>>,
    shape: Arc<Mutex<Option<(bool, Option<i64>)>>>,
    status: Arc<Mutex<(String, bool)>>,
    jump: Arc<Mutex<Option<f64>>>,
    window: String,
    tx: Sender<Event>,
    stage: Stage,
    /// Taken off every time before it is sent: a live stream's clock (years long) is brought to zero.
    base: u64,
    live: bool,
    /// The next frame is the first after a load or a jump.
    fresh: bool,
    /// No picture has been handed over since: a decoder can only begin at a key frame.
    need_key: bool,
    /// Where feeding began, and what was last shown (both as sent).
    origin: u64,
    shown: Option<u64>,
    shown_at: Instant,
    fed_since: Option<Instant>,
    fed_to: u64,
    /// Pictures and sound frames handed over.
    count: (u64, u64),
    paused: bool,
    eos: bool,
    stalled: bool,
    playing_due: bool,
    ever_shown: bool,
    refused: u32,
    seen: Vec<i32>,
    told_at: Instant,
    asked_at: Instant,
    asked: u32,
}

impl Feeder {
    fn run(&mut self, orders: &Receiver<Cmd>) {
        loop {
            loop {
                match orders.try_recv() {
                    Ok(Cmd::Close) | Err(TryRecvError::Disconnected) => return,
                    Ok(order) => self.order(order),
                    Err(TryRecvError::Empty) => break,
                }
            }
            if self.frames.closed() {
                return;
            }
            self.listen();
            if !self.step() {
                std::thread::sleep(Duration::from_millis(8));
            }
        }
    }

    fn running(&self) -> bool {
        matches!(self.stage, Stage::Running)
    }

    fn order(&mut self, order: Cmd) {
        match order {
            Cmd::Play => {
                self.paused = false;
                if self.running() {
                    self.pipe.play();
                }
            }
            Cmd::Pause => {
                self.paused = true;
                if self.running() {
                    self.pipe.pause();
                }
            }
            Cmd::Rate(rate) => {
                let ok = self.pipe.rate(rate);
                crate::log(&format!("fed: speed {rate} -> {ok}"));
            }
            // A jump: what waits here and in the television is dropped, and the maker starts again from there.
            Cmd::Seek(ms) if !self.live && !matches!(self.stage, Stage::Dead) => {
                if let Ok(mut to) = self.jump.lock() {
                    *to = Some(ms.max(0) as f64 / 1000.0);
                }
                self.frames.flush(true);
                if self.running() && self.fed_since.is_some() {
                    let ok = self.pipe.flush();
                    crate::log(&format!("fed: jump to {} s, flush -> {ok}", ms / 1000));
                }
                (self.fresh, self.need_key, self.shown, self.fed_since, self.eos, self.origin, self.fed_to) = (true, true, None, None, false, ms.max(0) as u64 * 1_000_000, 0);
                self.stall(true);
            }
            Cmd::Seek(_) | Cmd::Close => {}
        }
    }

    fn tell(&self, e: Event) {
        let _ = self.tx.send(e);
    }

    fn stall(&mut self, on: bool) {
        if self.stalled != on {
            self.stalled = on;
            self.tell(Event::Buffering(on));
        }
    }

    fn fail(&mut self, why: &str) {
        crate::log(&format!("fed: {why} ({} pictures and {} sound frames handed over)", self.count.0, self.count.1));
        // A player that never showed a picture is not asked again in this run: the other way is used.
        if !self.ever_shown {
            GAVE_UP.store(true, Ordering::Relaxed);
        }
        self.stage = Stage::Dead;
        self.tell(Event::Failed(why.to_string()));
    }

    /// Where playback is now, in the times that were sent.
    fn at(&self) -> u64 {
        self.shown.unwrap_or(self.origin)
    }

    /// A picture at `at` is on screen (the television said so, or its clock did).
    fn saw(&mut self, at: u64) {
        if self.shown.is_none() {
            crate::log(&format!("fed: first picture at {:.2} s, {:.1} s after the first frame was handed over", at as f64 / 1e9, self.fed_since.map_or(0.0, |t| t.elapsed().as_secs_f64())));
        }
        if self.shown.is_none_or(|s| at > s) {
            (self.shown, self.shown_at, self.ever_shown) = (Some(at), Instant::now(), true);
            self.stall(false);
            if std::mem::take(&mut self.playing_due) {
                self.tell(Event::Playing);
            }
            if self.told_at.elapsed() > Duration::from_millis(200) {
                self.told_at = Instant::now();
                self.tell(Event::Time((at / 1_000_000) as i64));
                let reach = self.frames.reach().0.map_or(0, |last| last.saturating_sub(self.base).saturating_sub(at));
                self.tell(Event::Buffered((reach / 1_000_000) as i64));
            }
        }
    }

    /// Takes in what the television's player said since the last look.
    fn listen(&mut self) {
        for (kind, num, text) in self.pipe.events() {
            match kind {
                pipe::LOADED if matches!(self.stage, Stage::Loading(_)) => {
                    self.stage = Stage::Running;
                    self.tell(Event::Loaded);
                    if !self.paused {
                        let ok = self.pipe.play();
                        crate::log(&format!("fed: loaded, play -> {ok}"));
                    }
                }
                // "Playing" before any picture means only that the order was taken: the screen is told at the first picture.
                pipe::PLAYING if self.shown.is_none() => self.playing_due = true,
                pipe::PLAYING => self.tell(Event::Playing),
                pipe::PAUSED => self.tell(Event::Paused),
                pipe::FRAME_SHOWN if self.fed_since.is_some() => self.saw(num.max(0) as u64),
                pipe::ENDED => self.tell(Event::Ended),
                pipe::ERROR_NUMBER | pipe::ERROR_TEXT => {
                    crate::log(&format!("fed: the TV's player reports an error: {num} {}", text.chars().take(200).collect::<String>()));
                    if !self.ever_shown {
                        // Only the refusal his LG gives every load ("601 Resource Allocation Error") is kept on the TV: one
                        // stream that cannot play must not turn the frame-fed way off where it works.
                        if num == 601 || text.contains("601") || text.to_lowercase().contains("resource allocation") {
                            remember_refusal();
                        }
                        self.fail("The TV's player could not play this stream");
                    }
                }
                // The first of every other kind goes to the log: this is how a television's dialect is learned.
                _ if !self.seen.contains(&kind) => {
                    self.seen.push(kind);
                    crate::log(&format!("fed< {kind:#x} {num} {}", text.chars().take(300).collect::<String>()));
                }
                _ => {}
            }
        }
        // The player's own clock is a second witness of where playback is (some firmware tells no frame events).
        if self.running() && self.fed_since.is_some() && self.asked_at.elapsed() > Duration::from_millis(250) {
            self.asked_at = Instant::now();
            let now = self.pipe.now();
            if self.asked < 6 {
                self.asked += 1;
                crate::log(&format!("fed: the player's clock says {now}"));
            }
            if now > 0 && (now as u64) + 1_000_000_000 >= self.origin && (now as u64) <= self.fed_to + 1_000_000_000 {
                self.saw(now as u64);
            }
        }
    }

    /// Does the next thing. False when there was nothing to do.
    fn step(&mut self) -> bool {
        match self.stage {
            Stage::Waiting => {
                if let Some((why, true)) = self.status.lock().ok().map(|s| s.clone()) {
                    self.stage = Stage::Dead;
                    self.tell(Event::Failed(why));
                    return false;
                }
                let Some(info) = self.info.lock().ok().and_then(|i| i.clone()) else { return false };
                // The frame rate is read off the first two pictures.
                let Some((first, second)) = self.frames.first_pictures() else { return false };
                if second.is_none() && !self.frames.finished() {
                    return false;
                }
                self.live = self.shape.lock().ok().and_then(|s| *s).is_some_and(|s| s.0);
                let fps = second.and_then(|s| payload::fps_of(s.saturating_sub(first)));
                let Some(options) = payload::load(&crate::media::app_id(), &self.window, &info, fps) else {
                    self.fail("This stream has no picture the TV's player takes");
                    return false;
                };
                crate::log(&format!("fed: loading {:?} at {:?}, sound {:?}{}", info.video, fps, info.audio, if self.live { ", live" } else { "" }));
                if !self.pipe.load(&options) {
                    self.fail("The TV's player did not take the stream");
                    return false;
                }
                if let Some((name, w, h)) = info.video {
                    let rate = fps.map_or(String::new(), |(r, k)| format!(" · {:.2} fps", r as f64 / k as f64));
                    self.tell(Event::Video(format!("{w}\u{d7}{h}{rate} · {name}")));
                }
                self.stage = Stage::Loading(Instant::now());
                true
            }
            Stage::Loading(since) => {
                if since.elapsed().as_secs_f64() > PATIENCE {
                    self.fail("The TV's player did not answer");
                }
                false
            }
            Stage::Running => self.feed(),
            Stage::Dead => false,
        }
    }

    /// Hands over frames up to a little past what is on screen. True when any were taken.
    fn feed(&mut self) -> bool {
        let mut busy = false;
        for _ in 0..48 {
            let until = if self.fresh { u64::MAX } else { self.at() + AHEAD + self.base };
            let Some(frame) = self.frames.pop(until) else { break };
            if frame.video && std::mem::take(&mut self.need_key) && !frame.key {
                self.need_key = true;
                continue;
            }
            if self.fresh {
                if self.live {
                    self.base = frame.dts;
                }
                let start = frame.pts.saturating_sub(self.base);
                (self.fresh, self.origin, self.fed_since, self.asked) = (false, frame.dts.saturating_sub(self.base), Some(Instant::now()), 0);
                // The player's clock is put where the frames begin before the first of them is handed over
                // (a stream that begins a few pictures past zero begins at zero for this purpose).
                if start >= 500_000_000 {
                    let ok = self.pipe.seek(start / 1_000_000);
                    crate::log(&format!("fed: frames begin at {:.2} s, seek -> {ok}", start as f64 / 1e9));
                }
            }
            let sent = frame.pts.saturating_sub(self.base);
            match self.pipe.feed(frame.video, sent, &frame.data) {
                Took::Ok => {
                    (busy, self.refused) = (true, 0);
                    if frame.video {
                        (self.count.0, self.fed_to) = (self.count.0 + 1, self.fed_to.max(sent));
                    } else {
                        self.count.1 += 1;
                    }
                }
                Took::Full => {
                    self.frames.unpop(frame);
                    break;
                }
                Took::Refused(why) => {
                    self.refused += 1;
                    if self.refused <= 3 {
                        crate::log(&format!("fed: a frame was refused: {}", why.chars().take(120).collect::<String>()));
                    }
                    if self.refused > 30 {
                        self.fail("The TV's player stopped taking the stream");
                        return false;
                    }
                }
            }
        }
        if !self.eos && self.frames.finished() {
            self.eos = true;
            let ok = self.pipe.eos();
            crate::log(&format!("fed: everything handed over ({} pictures, {} sound frames), end told -> {ok}", self.count.0, self.count.1));
        }
        if !self.paused && !self.eos {
            match self.shown {
                None if self.fed_since.is_some_and(|t| t.elapsed().as_secs_f64() > PATIENCE) => self.fail("The TV's player took the stream and showed nothing"),
                Some(_) if self.shown_at.elapsed() > Duration::from_millis(1500) => self.stall(true),
                _ => {}
            }
        }
        busy
    }
}
