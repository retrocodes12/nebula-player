//! Frames made from a DASH stream, waiting to be fed to the television's
//! decoders: the reserve such a stream plays from. The maker is held back when
//! enough is waiting; a jump empties it.
use super::es::Frame;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// How much may wait before the maker of the frames is held back.
const ROOM: usize = 56 << 20;

#[derive(Default)]
struct State {
    queue: VecDeque<Frame>,
    bytes: usize,
    done: bool,
    /// A jump was asked for and the maker has not taken it up: what it still sends belongs to the old place.
    stale: bool,
}

#[derive(Default)]
pub struct Frames {
    state: Mutex<State>,
    wake: Condvar,
    closed: AtomicBool,
}

impl Frames {
    /// Queues a frame, waiting while the feeder is behind. False once nobody is watching.
    pub fn push(&self, frame: Frame) -> bool {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while st.bytes > ROOM && !self.closed() {
            st = self.wake.wait_timeout(st, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
        }
        if self.closed() {
            return false;
        }
        if st.stale {
            return true;
        }
        st.bytes += frame.data.len();
        st.queue.push_back(frame);
        true
    }

    /// The next frame, when its decoding time is no later than `until` (nanoseconds).
    pub fn pop(&self, until: u64) -> Option<Frame> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.queue.front().is_none_or(|f| f.dts > until) {
            return None;
        }
        let frame = st.queue.pop_front()?;
        st.bytes -= frame.data.len();
        drop(st);
        self.wake.notify_all();
        Some(frame)
    }

    /// Puts back a frame the decoder had no room for.
    pub fn unpop(&self, frame: Frame) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.bytes += frame.data.len();
        st.queue.push_front(frame);
    }

    /// Empties the queue: `stale` when the feeder asks for a jump (frames are refused until the maker
    /// has taken the jump up), not stale when the maker starts again from the new place.
    pub fn flush(&self, stale: bool) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.queue.clear();
        (st.bytes, st.done, st.stale) = (0, false, stale);
        drop(st);
        self.wake.notify_all();
    }

    /// The decoding times of the first two pictures waiting (the second absent while only one waits).
    pub fn first_pictures(&self) -> Option<(u64, Option<u64>)> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut pictures = st.queue.iter().filter(|f| f.video).map(|f| f.dts);
        Some((pictures.next()?, pictures.next()))
    }

    pub fn finish(&self) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).done = true;
    }

    /// Everything has been made and taken.
    pub fn finished(&self) -> bool {
        self.state.lock().map(|s| s.done && s.queue.is_empty()).unwrap_or(true)
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        self.flush(false);
    }

    pub fn closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }

    /// How many seconds of frames wait.
    pub fn span(&self) -> f64 {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.queue.front().zip(st.queue.back()).map_or(0.0, |(first, last)| last.dts.saturating_sub(first.dts) as f64 / 1e9)
    }

    /// How far the waiting frames reach: the last one's time (nanoseconds), and how many bytes wait.
    pub fn reach(&self) -> (Option<u64>, usize) {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (st.queue.back().map(|f| f.dts), st.bytes)
    }
}
