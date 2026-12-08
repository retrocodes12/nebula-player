//! The download-ahead engine. A stream is not handed to the television as it
//! is: the app fetches it itself, over several connections at once, into
//! memory, minutes ahead of the playhead, and the television plays it from this
//! app over the loopback. A slow moment on the network is then covered by what
//! is already held, a jump inside it is instant, and the stream's server can be
//! sent the headers it asks for. What cannot be held this way (a playlist, a
//! server that hands out no stretches) is passed on to the television untouched.
mod cache;
pub mod relay;
mod feed;
mod http;
mod origin;

pub use feed::Feed;

use cache::{Cache, BLOCK};
use http::{range_of, request};
use origin::{Fail, Origin, Probe};
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Connections to the stream's server at once: the number it starts with, and the most it may grow to
/// when more of them really bring more.
const LANES: usize = 3;
const MOST_LANES: usize = 6;
/// Blocks asked for in one request.
const CHUNK: u64 = 4;
/// A player waiting this long for a byte is let go. Long: the lanes keep trying through a drop in the
/// line, and a connection the TV keeps open lets it carry on by itself when the bytes come again.
const PATIENCE: Duration = Duration::from_secs(120);
/// Waits between tries of the first look at a stream (a drop at the start is not the end of it).
const PROBE_WAITS: [u64; 4] = [1, 2, 3, 5];
/// The stream's server has refused every stretch for this long, its address looked up again: the link is dead.
#[cfg(not(test))]
const DEAD_AFTER: Duration = Duration::from_secs(12);
#[cfg(test)]
const DEAD_AFTER: Duration = Duration::from_secs(1);

struct State {
    /// A playlist with headers passed to the relay (kept while the stream is held).
    relayed: Option<relay::RelayHandle>,
    probe: Option<Result<Probe, String>>,
    cache: Option<Cache>,
    /// The television's open connections: an id and where each is reading.
    readers: Vec<(u64, u64)>,
    next_reader: u64,
    /// Where the newest connection last read: the playhead, as far as this side can tell.
    pos: u64,
    /// How many lanes may fetch (down to one when the server refuses more).
    lanes: usize,
    fetched: u64,
    /// (when, bytes fetched until then) over the last seconds, for the speed.
    marks: VecDeque<(Instant, u64)>,
    reprobing: bool,
    /// Trying more lanes: the speed before the last one was added, when that was, and whether the trying is over.
    tuned: (u64, Instant, bool),
    /// Since when every stretch has been refused as if the link ran out (cleared by any stretch that comes).
    gone_since: Option<Instant>,
}

struct Source {
    origin: Origin,
    state: Mutex<State>,
    wake: Condvar,
    closed: AtomicBool,
    budget: u64,
}

type Sources = Arc<Mutex<HashMap<u64, Arc<Source>>>>;

/// Ids of relay entries made from inside the server (a held stream that turned out to be a playlist).
static RELAYED: AtomicU64 = AtomicU64::new(1 << 40);

pub struct Engine {
    port: u16,
    next: AtomicU64,
    sources: Sources,
    feeds: Feeds,
    relays: relay::Relays,
}

type Feeds = Arc<Mutex<HashMap<u64, Arc<Feed>>>>;

/// A stream this app makes itself: play `url`, hand its pieces to `feed`; dropping this ends it.
pub struct FeedHandle {
    pub url: String,
    pub feed: Arc<Feed>,
    id: u64,
    feeds: Feeds,
}

impl Drop for FeedHandle {
    fn drop(&mut self) {
        self.feed.close();
        self.feeds.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.id);
    }
}

/// A stream being held: play `url`; dropping this lets everything go.
pub struct Handle {
    pub url: String,
    id: u64,
    src: Arc<Source>,
    sources: Sources,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Stats {
    pub len: u64,
    /// Where the television is reading.
    pub pos: u64,
    /// Bytes ready in one piece from there on.
    pub ahead: u64,
    pub held: u64,
    /// Bytes a second coming in.
    pub speed: u64,
    pub lanes: usize,
    /// The link has stopped answering for good (it ran out): only a fresh one from the add-on helps.
    pub dead: bool,
}

/// How much memory a stream may take: under half of what the system says is
/// free for the taking, within sensible bounds.
pub fn budget() -> u64 {
    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kb = info.lines().find(|l| l.starts_with("MemAvailable:")).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok()).unwrap_or(256 * 1024);
    (kb * 1024 * 35 / 100).clamp(40 << 20, 256 << 20)
}

fn lock(src: &Source) -> MutexGuard<'_, State> {
    src.state.lock().unwrap_or_else(|e| e.into_inner())
}

impl Engine {
    /// Starts listening on the loopback. None when the port cannot be had (streams then play directly).
    pub fn start() -> Option<Engine> {
        let listener = TcpListener::bind("127.0.0.1:0").ok()?;
        let port = listener.local_addr().ok()?.port();
        let (sources, feeds, relays): (Sources, Feeds, relay::Relays) = (Arc::default(), Arc::default(), Arc::default());
        let (held, made, passed) = (sources.clone(), feeds.clone(), relays.clone());
        std::thread::spawn(move || {
            for sock in listener.incoming().flatten() {
                let (held, made, passed) = (held.clone(), made.clone(), passed.clone());
                std::thread::spawn(move || serve(sock, &held, &made, &passed, port));
            }
        });
        Some(Engine { port, next: AtomicU64::new(1), sources, feeds, relays })
    }

    /// An HLS stream whose server wants headers: played through this app (see `relay`).
    pub fn relay(&self, url: &str, headers: Vec<(String, String)>) -> relay::RelayHandle {
        relay::open(&self.relays, &self.next, self.port, url, headers)
    }

    /// A stream this app will make itself (see `Feed`).
    pub fn feed(&self) -> FeedHandle {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let feed = Arc::new(Feed::default());
        self.feeds.lock().unwrap_or_else(|e| e.into_inner()).insert(id, feed.clone());
        FeedHandle { url: format!("http://127.0.0.1:{}/d/{id}/stream.mp4", self.port), feed, id, feeds: self.feeds.clone() }
    }

    /// Starts holding `url`. None for what is plainly a playlist: the television reads those itself.
    pub fn open(&self, url: &str, headers: Vec<(String, String)>, budget: u64) -> Option<Handle> {
        let path = url.split(['?', '#']).next().unwrap_or("").to_lowercase();
        if !(url.starts_with("http://") || url.starts_with("https://")) || path.ends_with(".m3u8") || path.ends_with(".mpd") {
            return None;
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let state = State { relayed: None, probe: None, cache: None, readers: Vec::new(), next_reader: 1, pos: 0, lanes: LANES, fetched: 0, marks: VecDeque::new(), reprobing: false, tuned: (0, Instant::now(), false), gone_since: None };
        let src = Arc::new(Source { origin: Origin::new(url, headers), state: Mutex::new(state), wake: Condvar::new(), closed: AtomicBool::new(false), budget });
        self.sources.lock().unwrap_or_else(|e| e.into_inner()).insert(id, src.clone());
        let first = src.clone();
        std::thread::spawn(move || {
            let mut probe = first.origin.probe();
            // A connection that drops at the start is tried again, and a busy server (429, 408); one that says no (other 4xx) is not.
            for wait in PROBE_WAITS {
                match &probe {
                    Err(why) if (!why.contains("answered 4") || why.contains("answered 429") || why.contains("answered 408")) && !first.closed.load(Ordering::Relaxed) => {
                        crate::log(&format!("ahead: the first look failed ({why}), trying again in {wait} s"));
                        std::thread::sleep(Duration::from_secs(wait));
                        probe = first.origin.probe();
                    }
                    _ => break,
                }
            }
            if let Err(why) = &probe {
                crate::log(&format!("ahead: the stream cannot be held ({why})"));
            }
            let caching = probe.as_ref().is_ok_and(|p| p.ranges && !p.playlist);
            {
                let mut st = lock(&first);
                st.cache = probe.as_ref().ok().filter(|_| caching).map(|p| Cache::new(p.len, first.budget));
                st.probe = Some(probe);
            }
            first.wake.notify_all();
            if caching {
                for lane in 0..MOST_LANES {
                    let src = first.clone();
                    std::thread::spawn(move || work(&src, lane));
                }
            }
        });
        // The name's ending tells a player what kind of file to expect.
        let ext = ["mkv", "mp4", "m4v", "mov", "avi", "webm", "ts"].iter().find(|e| path.ends_with(&format!(".{e}"))).map(|e| format!(".{e}")).unwrap_or_default();
        Some(Handle { url: format!("http://127.0.0.1:{}/s/{id}/stream{ext}", self.port), id, src, sources: self.sources.clone() })
    }
}

impl Handle {
    /// Where the stream's address led, once the first look has followed its redirects.
    pub fn resolved(&self) -> Option<String> {
        lock(&self.src).probe.as_ref().is_some_and(|p| p.is_ok()).then(|| self.src.origin.now())
    }

    pub fn stats(&self) -> Option<Stats> {
        let mut st = lock(&self.src);
        let speed = speed_of(&mut st);
        let dead = st.gone_since.is_some_and(|t| t.elapsed() > DEAD_AFTER);
        let c = st.cache.as_ref()?;
        Some(Stats { len: c.len(), pos: st.pos, ahead: c.ahead(st.pos), held: c.held_bytes(), speed, lanes: st.lanes, dead })
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.src.closed.store(true, Ordering::Relaxed);
        self.sources.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.id);
        // The memory goes back at once, not when the last thread notices.
        lock(&self.src).cache = None;
        self.src.wake.notify_all();
    }
}

/// Bytes a second over the last few seconds.
fn speed_of(st: &mut State) -> u64 {
    let now = Instant::now();
    while st.marks.len() > 1 && st.marks.front().is_some_and(|(at, _)| now.duration_since(*at) > Duration::from_secs(4)) {
        st.marks.pop_front();
    }
    match (st.marks.front(), st.marks.back()) {
        (Some((a, x)), Some((b, y))) if b.duration_since(*a) > Duration::from_millis(300) && now.duration_since(*b) < Duration::from_secs(2) => ((y - x) as f64 / b.duration_since(*a).as_secs_f64()) as u64,
        _ => 0,
    }
}

fn free_memory() -> u64 {
    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    info.lines().find(|l| l.starts_with("MemAvailable:")).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok()).map_or(u64::MAX, |kb| kb * 1024)
}

/// Looked at every few seconds by the first lane: is the system short of memory, and would another
/// connection bring more (some servers give each connection its own share, some share one line among them)?
fn tune(src: &Source) {
    let free = free_memory();
    let mut st = lock(src);
    if let Some(c) = st.cache.as_mut() {
        if free < 48 << 20 {
            c.resize(-24, src.budget);
        } else if free > 140 << 20 {
            c.resize(8, src.budget);
        }
    }
    let (before, since, settled) = st.tuned;
    if settled || since.elapsed() < Duration::from_secs(6) {
        return;
    }
    // Only while the lanes are flat out (nothing held ahead) does their number say anything about speed.
    let starving = st.cache.as_ref().is_some_and(|c| c.ahead(st.pos) < 6 * BLOCK);
    let now = speed_of(&mut st);
    if !starving || now == 0 {
        st.tuned.1 = Instant::now();
        return;
    }
    if before == 0 {
        // First measure: add a lane and see.
        st.tuned = (now, Instant::now(), false);
        st.lanes = (st.lanes + 1).min(MOST_LANES);
    } else if now as f64 > before as f64 * 1.15 && st.lanes < MOST_LANES {
        st.tuned = (now, Instant::now(), false);
        st.lanes += 1;
    } else {
        // The last lane brought nothing: it goes, and the matter is settled.
        if (now as f64) < before as f64 * 1.15 {
            st.lanes = st.lanes.saturating_sub(1).max(1);
        }
        st.tuned.2 = true;
    }
}

/// One lane: fetches the next wanted stretch, again and again, until the stream is let go.
fn work(src: &Source, lane: usize) {
    let mut fails = 0u32;
    let mut tuned = Instant::now();
    while !src.closed.load(Ordering::Relaxed) {
        if lane == 0 && tuned.elapsed() > Duration::from_secs(2) {
            tuned = Instant::now();
            tune(src);
        }
        let job = {
            let mut st = lock(src);
            let main = st.pos / BLOCK;
            let urgent: Vec<u64> = st.readers.iter().rev().map(|(_, pos)| pos / BLOCK).collect();
            let claimed = if lane < st.lanes { st.cache.as_mut().and_then(|c| c.claim(&urgent, main, CHUNK).map(|j| (j, c.len()))) } else { None };
            if claimed.is_none() {
                let _ = src.wake.wait_timeout(st, Duration::from_millis(250));
            }
            claimed
        };
        let Some(((start, n), len)) = job else { continue };
        let (from, to) = (start * BLOCK, ((start + n) * BLOCK).min(len) - 1);
        let mut buf: Vec<u8> = Vec::with_capacity(BLOCK as usize);
        let mut ix = start;
        let result = src.origin.fetch(from, to, |mut bytes| {
            while !bytes.is_empty() {
                let take = (BLOCK as usize - buf.len()).min(bytes.len());
                buf.extend_from_slice(&bytes[..take]);
                bytes = &bytes[take..];
                if ix * BLOCK + buf.len() as u64 == ((ix + 1) * BLOCK).min(len) {
                    let mut st = lock(src);
                    let main = st.pos / BLOCK;
                    st.fetched += buf.len() as u64;
                    let total = st.fetched;
                    st.marks.push_back((Instant::now(), total));
                    let full = std::mem::replace(&mut buf, Vec::with_capacity(BLOCK as usize));
                    ix += 1;
                    let waited_for = st.readers.iter().any(|(_, pos)| pos / BLOCK == ix);
                    let Some(c) = st.cache.as_mut() else { return false };
                    c.put(ix - 1, full, main);
                    let go_on = c.wanted(ix, main) || waited_for;
                    drop(st);
                    src.wake.notify_all();
                    // A jump elsewhere makes the rest of this stretch useless: stop and fetch what is wanted.
                    if !go_on || src.closed.load(Ordering::Relaxed) {
                        return false;
                    }
                }
            }
            true
        });
        if let Some(c) = lock(src).cache.as_mut() {
            c.release(ix, (start + n).saturating_sub(ix));
        }
        match result {
            Ok(()) => {
                fails = 0;
                lock(src).gone_since = None;
            }
            Err(Fail::Busy) => {
                // The server will not take this many connections: one lane goes on alone.
                lock(src).lanes = 1;
                std::thread::sleep(Duration::from_millis(700));
            }
            Err(Fail::Gone) => {
                // The link ran out: the address the add-on gave is followed again, by one lane.
                let mine = !std::mem::replace(&mut lock(src).reprobing, true);
                if mine {
                    let again = src.origin.probe();
                    let mut st = lock(src);
                    st.reprobing = false;
                    // Still refused at the add-on's own address: the clock towards "dead" runs.
                    if again.is_err() {
                        st.gone_since.get_or_insert_with(Instant::now);
                    }
                }
                fails += 1;
                std::thread::sleep(Duration::from_millis(400 * fails.min(8) as u64));
            }
            Err(Fail::Other) => {
                fails += 1;
                std::thread::sleep(Duration::from_millis(200 * fails.min(10) as u64));
            }
        }
    }
}

/// Answers one connection from the television.
fn serve(mut sock: TcpStream, sources: &Sources, feeds: &Feeds, relays: &relay::Relays, port: u16) {
    let Some((method, path, range)) = request(&mut sock) else { return };
    if path.starts_with("/h/") {
        return relay::serve(&mut sock, relays, port, &path, range.as_deref());
    }
    if let Some(id) = path.strip_prefix("/d/").and_then(|p| p.split('/').next()).and_then(|v| v.parse::<u64>().ok()) {
        let feed = feeds.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned();
        return match feed {
            Some(f) => f.serve(&mut sock, &method, range.as_deref()),
            None => {
                let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        };
    }
    let id = path.strip_prefix("/s/").and_then(|p| p.split('/').next()).and_then(|v| v.parse::<u64>().ok());
    let src = id.and_then(|id| sources.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned());
    let Some(src) = src else {
        let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };
    // The stream's length is needed before anything can be said: wait for it.
    let asked = Instant::now();
    let probe = loop {
        let st = lock(&src);
        if let Some(p) = &st.probe {
            break p.clone();
        }
        if src.closed.load(Ordering::Relaxed) || asked.elapsed() > PATIENCE {
            return;
        }
        let _ = src.wake.wait_timeout(st, Duration::from_millis(200));
    };
    let probe = match probe {
        Ok(p) if p.ranges && !p.playlist => p,
        // A playlist (whatever its name): through the relay, which sends headers and decrypts what the TV cannot.
        Ok(p) if p.playlist => {
            // One relay entry for the held stream, made at the first ask and kept while it is held.
            let to = lock(&src).relayed.get_or_insert_with(|| relay::open(relays, &RELAYED, port, &src.origin.first, src.origin.headers.clone())).url.clone();
            let _ = sock.write_all(format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
            return;
        }
        // Not something to hold: the television is sent to the stream's own address.
        Ok(_) => {
            let _ = sock.write_all(format!("HTTP/1.1 302 Found\r\nLocation: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", src.origin.first).as_bytes());
            return;
        }
        Err(_) => {
            let _ = sock.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        }
    };
    let Some((from, to)) = range_of(range.as_deref(), probe.len) else {
        let _ = sock.write_all(format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", probe.len).as_bytes());
        return;
    };
    let status = if range.is_some() { "206 Partial Content" } else { "200 OK" };
    let kind = if probe.kind.is_empty() { "application/octet-stream" } else { probe.kind.as_str() };
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{to}/{}\r\nConnection: close\r\n\r\n", to - from + 1, probe.len);
    if sock.write_all(head.as_bytes()).is_err() || method == "HEAD" {
        return;
    }
    let me = {
        let mut st = lock(&src);
        let me = st.next_reader;
        st.next_reader += 1;
        st.readers.push((me, from));
        st.pos = from;
        me
    };
    src.wake.notify_all();
    let mut pos = from;
    'send: while pos <= to {
        let waiting = Instant::now();
        let block = loop {
            let mut st = lock(&src);
            if let Some(b) = st.cache.as_ref().and_then(|c| c.get(pos / BLOCK)) {
                break b;
            }
            if src.closed.load(Ordering::Relaxed) || st.cache.is_none() || waiting.elapsed() > PATIENCE {
                break 'send;
            }
            // Still the newest connection: the lanes follow it.
            if st.readers.last().is_some_and(|(id, _)| *id == me) {
                st.pos = pos;
            }
            let _ = src.wake.wait_timeout(st, Duration::from_millis(300));
        };
        let at = (pos % BLOCK) as usize;
        let end = ((to + 1 - pos / BLOCK * BLOCK) as usize).min(block.len());
        if at >= end || sock.write_all(&block[at..end]).is_err() {
            break;
        }
        pos += (end - at) as u64;
        let mut st = lock(&src);
        if let Some(r) = st.readers.iter_mut().find(|(id, _)| *id == me) {
            r.1 = pos;
        }
        if st.readers.last().is_some_and(|(id, _)| *id == me) {
            st.pos = pos;
        }
        drop(st);
        src.wake.notify_all();
    }
    lock(&src).readers.retain(|(id, _)| *id != me);
}

#[cfg(test)]
mod tests;
