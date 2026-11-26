//! A stream this app makes itself, piece by piece (a DASH stream put together
//! and decrypted here): the television reads it from the loopback as one
//! endless file. Pieces wait in memory until the television takes them, which
//! is the reserve such a stream plays from.
use std::collections::VecDeque;
use std::io::Write;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How much may wait for the television before the maker of the stream is held back.
const ROOM: usize = 48 << 20;

#[derive(Default)]
struct State {
    /// What every connection is sent first (what a player needs before any piece).
    head: Option<Arc<Vec<u8>>>,
    queue: VecDeque<Arc<Vec<u8>>>,
    bytes: usize,
    /// No more pieces will come.
    done: bool,
}

#[derive(Default)]
pub struct Feed {
    state: Mutex<State>,
    wake: Condvar,
    closed: AtomicBool,
}

impl Feed {
    pub fn set_head(&self, head: Vec<u8>) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).head = Some(Arc::new(head));
        self.wake.notify_all();
    }

    /// Hands over the next piece, waiting while the television is behind. False once nobody is watching.
    pub fn push(&self, piece: Vec<u8>) -> bool {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while st.bytes > ROOM && !self.closed.load(Ordering::Relaxed) {
            st = self.wake.wait_timeout(st, Duration::from_millis(250)).unwrap_or_else(|e| e.into_inner()).0;
        }
        if self.closed.load(Ordering::Relaxed) {
            return false;
        }
        st.bytes += piece.len();
        st.queue.push_back(Arc::new(piece));
        drop(st);
        self.wake.notify_all();
        true
    }

    pub fn finish(&self) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).done = true;
        self.wake.notify_all();
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.queue.clear();
        st.bytes = 0;
        drop(st);
        self.wake.notify_all();
    }

    pub fn closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }

    /// Bytes made and not yet taken by the television.
    pub fn waiting(&self) -> usize {
        self.state.lock().map(|s| s.bytes).unwrap_or(0)
    }

    /// Sends the stream down one connection for as long as it lasts.
    pub fn serve(&self, sock: &mut TcpStream) {
        let asked = Instant::now();
        let head = loop {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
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
        if sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nConnection: close\r\n\r\n").is_err() || sock.write_all(&head).is_err() {
            return;
        }
        loop {
            let piece = {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if let Some(p) = st.queue.pop_front() {
                        st.bytes -= p.len();
                        break Some(p);
                    }
                    if st.done || self.closed() {
                        break None;
                    }
                    st = self.wake.wait_timeout(st, Duration::from_millis(250)).unwrap_or_else(|e| e.into_inner()).0;
                }
            };
            self.wake.notify_all();
            match piece {
                Some(p) if sock.write_all(&p).is_ok() => {}
                _ => return,
            }
        }
    }
}
