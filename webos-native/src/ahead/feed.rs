//! A stream this app makes itself, piece by piece (a DASH stream put together
//! and decrypted here): the television reads it from the loopback as one
//! endless file. Pieces wait in memory until the television takes them, which
//! is the reserve such a stream plays from.
//!
//! A television may open the address more than once (a look at it first, then
//! the playing). Every connection therefore reads from a place of its own:
//! one that takes a piece does not take it from the next. A piece given out
//! once only left the second connection a stream that began in the middle of
//! a group of pictures, with nothing for a decoder to begin from.
use std::collections::VecDeque;
use std::io::Write;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How much may be held, waiting for the television or kept for another connection, before the maker of
/// the stream is held back.
const ROOM: usize = 48 << 20;
/// The stream's start is kept until this much has gone out; after that, what went out since the last
/// key frame. Never more than this is kept.
const START: usize = 24 << 20;

struct Piece {
    bytes: Arc<Vec<u8>>,
    /// A picture piece that begins with a key frame: a connection can begin here.
    key: bool,
}

/// Pieces are numbered from 0 in the order they are made.
#[derive(Default)]
struct State {
    /// What every connection is sent first (what a player needs before any piece).
    head: Option<Arc<Vec<u8>>>,
    /// The pieces still held, oldest first, and the number of the oldest.
    pieces: VecDeque<Piece>,
    first: u64,
    /// The number of the first piece no connection has taken yet.
    taken: u64,
    /// Bytes no connection has taken; bytes taken and kept; all the bytes taken so far.
    waiting: usize,
    kept: usize,
    gone: usize,
    /// No more pieces will come.
    done: bool,
}

impl State {
    /// The place in `pieces` of the last key frame that has been taken.
    fn last_key(&self) -> Option<usize> {
        let taken = (self.taken - self.first) as usize;
        self.pieces.iter().take(taken).rposition(|p| p.key)
    }

    /// The piece a new connection begins with: the first while the start is still here, else the last key
    /// frame taken, else the next one to come.
    fn begin(&self) -> u64 {
        if self.first == 0 {
            return 0;
        }
        let ahead = (self.taken - self.first) as usize;
        let next = || self.pieces.iter().skip(ahead).position(|p| p.key).map(|i| i + ahead);
        self.first + self.last_key().or_else(next).unwrap_or(ahead) as u64
    }

    /// The piece at a connection's place, which moves on by one. A connection left so far behind that its
    /// piece is gone goes on from where a new one would begin.
    fn take(&mut self, at: &mut u64) -> Option<Arc<Vec<u8>>> {
        if *at < self.first {
            *at = self.begin();
        }
        let bytes = self.pieces.get((*at - self.first) as usize)?.bytes.clone();
        *at += 1;
        if *at > self.taken {
            self.taken = *at;
            self.waiting -= bytes.len();
            self.kept += bytes.len();
            self.gone += bytes.len();
            self.let_go();
        }
        Some(bytes)
    }

    /// Lets go of what no new connection would begin with.
    fn let_go(&mut self) {
        if self.gone <= START {
            return;
        }
        let taken = (self.taken - self.first) as usize;
        self.drop_first(self.last_key().unwrap_or(taken));
        // Pictures with very few key frames: not kept without end.
        if self.kept > START {
            self.drop_first((self.taken - self.first) as usize);
        }
    }

    /// Drops the first `n` pieces (all of them taken).
    fn drop_first(&mut self, n: usize) {
        for p in self.pieces.drain(..n) {
            self.kept -= p.bytes.len();
        }
        self.first += n as u64;
    }
}

#[derive(Default)]
pub struct Feed {
    state: Mutex<State>,
    wake: Condvar,
    closed: AtomicBool,
    /// How many connections there have been (named in the log).
    opened: AtomicU32,
}

impl Feed {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_head(&self, head: Vec<u8>) {
        self.lock().head = Some(Arc::new(head));
        self.wake.notify_all();
    }

    /// Hands over the next piece (`key`: a picture piece beginning with a key frame), waiting while the
    /// television is behind. False once nobody is watching.
    pub fn push(&self, piece: Vec<u8>, key: bool) -> bool {
        let mut st = self.lock();
        while st.waiting + st.kept > ROOM && !self.closed() {
            st = self.wake.wait_timeout(st, Duration::from_millis(250)).unwrap_or_else(|e| e.into_inner()).0;
        }
        if self.closed() {
            return false;
        }
        st.waiting += piece.len();
        st.pieces.push_back(Piece { bytes: Arc::new(piece), key });
        drop(st);
        self.wake.notify_all();
        true
    }

    pub fn finish(&self) {
        self.lock().done = true;
        self.wake.notify_all();
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        let mut st = self.lock();
        st.first += st.pieces.len() as u64;
        st.taken = st.first;
        st.pieces.clear();
        (st.waiting, st.kept) = (0, 0);
        drop(st);
        self.wake.notify_all();
    }

    pub fn closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }

    /// Bytes made and not yet taken by the television.
    pub fn waiting(&self) -> usize {
        self.lock().waiting
    }

    /// Answers one connection: sends the stream down it for as long as it lasts. A `HEAD` is only told what it is.
    pub fn serve(&self, sock: &mut TcpStream, method: &str, range: Option<&str>) {
        const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nConnection: close\r\n\r\n";
        let n = self.opened.fetch_add(1, Ordering::Relaxed) + 1;
        let asked = Instant::now();
        let who = format!("feed: connection {n} ({method}{})", range.map(|r| format!(", {r}")).unwrap_or_default());
        if method == "HEAD" {
            crate::log(&who);
            let _ = sock.write_all(OK);
            return;
        }
        let head = loop {
            let st = self.lock();
            if let Some(h) = &st.head {
                break h.clone();
            }
            // Nothing could be made of the stream: the player is told so instead of left waiting.
            if st.done || self.closed() || asked.elapsed() > Duration::from_secs(40) {
                let _ = sock.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                return;
            }
            let _ = self.wake.wait_timeout(st, Duration::from_millis(200));
        };
        let mut at = self.lock().begin();
        crate::log(&format!("{who} begins at piece {at}"));
        let mut sent = 0;
        if sock.write_all(OK).is_ok() && sock.write_all(&head).is_ok() {
            while let Some(piece) = self.next(&mut at) {
                if sock.write_all(&piece).is_err() {
                    break;
                }
                sent += piece.len();
            }
        }
        crate::log(&format!("feed: connection {n} ended after {:.1} s, {} KB sent", asked.elapsed().as_secs_f64(), sent >> 10));
    }

    /// The next piece for a connection at `at`, once there is one. `None`: there will be no more.
    fn next(&self, at: &mut u64) -> Option<Arc<Vec<u8>>> {
        let mut st = self.lock();
        loop {
            if self.closed() {
                return None;
            }
            if let Some(p) = st.take(at) {
                drop(st);
                self.wake.notify_all();
                return Some(p);
            }
            if st.done {
                return None;
            }
            st = self.wake.wait_timeout(st, Duration::from_millis(250)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;

    /// A feed of `n` pieces of `size` bytes, each filled with its number; every fourth begins with a key frame.
    fn feed(n: u8, size: usize) -> Feed {
        let f = Feed::default();
        f.set_head(b"HEAD".to_vec());
        (0..n).for_each(|i| assert!(f.push(vec![i; size], i % 4 == 0)));
        f
    }

    /// (The number of the oldest piece held, where a new connection begins, the bytes taken and kept.)
    fn held(f: &Feed) -> (u64, u64, usize) {
        let st = f.lock();
        (st.first, st.begin(), st.kept)
    }

    fn some(f: &Feed, at: &mut u64, n: usize) -> Vec<u8> {
        (0..n).map(|_| f.lock().take(at).expect("a piece")[0]).collect()
    }

    #[test]
    fn a_second_connection_gets_the_same_start() {
        let f = feed(10, 1000);
        let mut first = f.lock().begin();
        assert_eq!(some(&f, &mut first, 6), [0, 1, 2, 3, 4, 5]);
        let mut second = f.lock().begin();
        assert_eq!(some(&f, &mut second, 8), [0, 1, 2, 3, 4, 5, 6, 7]);
        // The first goes on from its own place; only what neither has taken waits.
        assert_eq!(some(&f, &mut first, 1), [6]);
        assert_eq!(f.waiting(), 2000);
    }

    #[test]
    fn once_the_start_is_gone_a_connection_begins_with_a_key_frame() {
        // Pieces of 4 MB: the start is let go once more than 24 MB (six of them) have gone out.
        let f = feed(10, 4 << 20);
        let mut first = f.lock().begin();
        some(&f, &mut first, 6);
        assert_eq!(held(&f), (0, 0, 6 * (4 << 20)));
        some(&f, &mut first, 1);
        assert_eq!(held(&f), (4, 4, 3 * (4 << 20)));
        some(&f, &mut first, 2);
        assert_eq!(held(&f), (8, 8, 4 << 20));
        // One left behind goes on from a key frame, not from whatever is oldest.
        let mut behind = 2;
        assert_eq!(some(&f, &mut behind, 1), [8]);
    }

    #[test]
    fn a_stream_without_key_frames_is_not_kept_without_end() {
        let f = Feed::default();
        let mut at = 0;
        for i in 0..40u8 {
            assert!(f.push(vec![i; 4 << 20], i == 0));
            assert_eq!(some(&f, &mut at, 1), [i]);
            assert!(held(&f).2 <= START);
        }
        assert_eq!(held(&f), (40, 40, 0));
    }

    #[test]
    fn a_look_at_the_address_takes_nothing() {
        let f = Arc::new(feed(3, 5));
        f.finish();
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let to = door.local_addr().unwrap();
        let ask = |method: &'static str| {
            let f = f.clone();
            let mut tv = TcpStream::connect(to).unwrap();
            let (mut sock, _) = door.accept().unwrap();
            std::thread::spawn(move || f.serve(&mut sock, method, None));
            let mut got = Vec::new();
            tv.read_to_end(&mut got).unwrap();
            let body = got.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
            got.split_off(body)
        };
        let whole = [b"HEAD".to_vec(), vec![0; 5], vec![1; 5], vec![2; 5]].concat();
        assert!(ask("HEAD").is_empty());
        assert_eq!(ask("GET"), whole);
        assert_eq!(ask("GET"), whole);
    }

    #[test]
    fn closing_lets_everything_go() {
        let f = feed(5, 100);
        let mut at = f.lock().begin();
        some(&f, &mut at, 2);
        f.close();
        assert_eq!(f.waiting(), 0);
        assert!(f.next(&mut at).is_none() && !f.push(vec![1], true));
    }
}
