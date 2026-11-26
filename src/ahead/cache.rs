//! What has been downloaded of a stream: megabyte blocks kept in memory, the
//! ones around the playhead and ahead of it; and the choice of what to fetch next.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const BLOCK: u64 = 1 << 20;
/// Blocks kept behind the playhead, for a short step back.
const BEHIND: u64 = 8;
/// The file's first and last blocks are never dropped: players return to them (the index of an
/// MKV or MP4 sits at one end) at every jump.
const PINNED: u64 = 2;

pub struct Cache {
    len: u64,
    /// How many blocks may be held besides the pinned ones.
    budget: u64,
    blocks: HashMap<u64, Arc<Vec<u8>>>,
    /// Blocks a worker is fetching now.
    flying: HashSet<u64>,
}

impl Cache {
    pub fn new(len: u64, budget_bytes: u64) -> Cache {
        Cache { len, budget: (budget_bytes / BLOCK).max(BEHIND + 4), blocks: HashMap::new(), flying: HashSet::new() }
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    /// How many blocks the whole stream is.
    pub fn count(&self) -> u64 {
        self.len.div_ceil(BLOCK)
    }

    fn pinned(&self, ix: u64) -> bool {
        ix < PINNED || ix + PINNED >= self.count()
    }

    /// How many blocks ahead of the playhead are worth holding.
    pub fn window(&self) -> u64 {
        self.budget - BEHIND
    }

    pub fn get(&self, ix: u64) -> Option<Arc<Vec<u8>>> {
        self.blocks.get(&ix).cloned()
    }

    /// Whether block `ix` is still wanted by a playhead at block `main` (a worker stops a fetch that is not).
    pub fn wanted(&self, ix: u64, main: u64) -> bool {
        self.pinned(ix) || (ix + BEHIND >= main && ix < main + self.window())
    }

    /// What a worker should fetch next: the first block and how many, at most `max`. A reader waiting
    /// for a block comes first (`urgent`), then the stretch ahead of the playhead (`main`).
    pub fn claim(&mut self, urgent: &[u64], main: u64, max: u64) -> Option<(u64, u64)> {
        let total = self.count();
        let free = |c: &Cache, ix: u64| ix < total && !c.blocks.contains_key(&ix) && !c.flying.contains(&ix);
        let start = urgent.iter().copied().find(|ix| free(self, *ix)).or_else(|| (main..(main + self.window()).min(total)).find(|ix| free(self, *ix)))?;
        let mut n = 0;
        while n < max && free(self, start + n) && (n == 0 || self.wanted(start + n, main)) {
            self.flying.insert(start + n);
            n += 1;
        }
        Some((start, n))
    }

    /// A fetch gave up on these blocks: another may take them.
    pub fn release(&mut self, from: u64, n: u64) {
        for ix in from..from + n {
            self.flying.remove(&ix);
        }
    }

    /// Stores a fetched block and drops what the playhead at `main` has left behind, down to the budget.
    pub fn put(&mut self, ix: u64, data: Vec<u8>, main: u64) {
        self.flying.remove(&ix);
        self.blocks.insert(ix, Arc::new(data));
        // What the playhead has passed is let go at once: memory is for what lies ahead.
        let passed: Vec<u64> = self.blocks.keys().copied().filter(|k| !self.pinned(*k) && k + BEHIND < main).collect();
        for k in passed {
            self.blocks.remove(&k);
        }
        let held = self.blocks.keys().filter(|k| !self.pinned(**k)).count() as u64;
        if held <= self.budget {
            return;
        }
        // Farthest from the playhead goes first: what lies behind it, then what lies beyond the window.
        let mut loose: Vec<u64> = self.blocks.keys().copied().filter(|k| !self.pinned(*k) && !self.wanted(*k, main)).collect();
        loose.sort_by_key(|k| std::cmp::Reverse(k.abs_diff(main)));
        for k in loose.into_iter().take((held - self.budget) as usize) {
            self.blocks.remove(&k);
        }
    }

    /// How many bytes are ready in one piece from byte `pos` on.
    pub fn ahead(&self, pos: u64) -> u64 {
        let mut ix = pos / BLOCK;
        let mut end = pos;
        while let Some(b) = self.blocks.get(&ix) {
            end = ix * BLOCK + b.len() as u64;
            ix += 1;
        }
        end.saturating_sub(pos)
    }

    /// Makes the budget smaller (the system is short of memory) or larger again, within what it started with.
    pub fn resize(&mut self, blocks: i64, most: u64) {
        self.budget = (self.budget as i64 + blocks).clamp((BEHIND + 16) as i64, (most / BLOCK).max(BEHIND + 16) as i64) as u64;
    }

    pub fn held_bytes(&self) -> u64 {
        self.blocks.values().map(|b| b.len() as u64).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block() -> Vec<u8> {
        vec![0u8; BLOCK as usize]
    }

    #[test]
    fn a_waiting_reader_comes_before_the_stretch_ahead() {
        let mut c = Cache::new(100 * BLOCK, 40 * BLOCK);
        // Nothing held: the playhead's own block first, four at a time.
        assert_eq!(c.claim(&[10], 10, 4), Some((10, 4)));
        // Those are in flight: the next worker goes on after them.
        assert_eq!(c.claim(&[10], 10, 4), Some((14, 4)));
        // A second reader at the end of the file is served at once.
        assert_eq!(c.claim(&[10, 99], 10, 4), Some((99, 1)));
        c.release(14, 4);
        assert_eq!(c.claim(&[10], 10, 2), Some((14, 2)));
    }

    #[test]
    fn nothing_is_fetched_beyond_the_window_or_the_end() {
        let mut c = Cache::new(20 * BLOCK + 5, 12 * BLOCK);
        assert_eq!(c.count(), 21);
        assert_eq!(c.window(), 4);
        assert_eq!(c.claim(&[], 3, 16), Some((3, 4)));
        assert_eq!(c.claim(&[], 3, 16), None);
        assert_eq!(c.claim(&[], 19, 16), Some((19, 2)));
    }

    #[test]
    fn what_the_playhead_left_behind_is_dropped_first_and_the_ends_stay() {
        let mut c = Cache::new(200 * BLOCK, 12 * BLOCK);
        for ix in [0, 1, 199] {
            c.put(ix, block(), 0);
        }
        for ix in 20..32 {
            c.put(ix, block(), 20);
        }
        // The playhead jumped far ahead: the old stretch goes as the new one fills.
        for ix in 100..112 {
            c.put(ix, block(), 104);
        }
        assert!(c.get(0).is_some() && c.get(1).is_some() && c.get(199).is_some());
        assert!((20..32).all(|ix| c.get(ix).is_none()));
        assert!((100..112).all(|ix| c.get(ix).is_some()));
        assert_eq!(c.ahead(104 * BLOCK + 10), 8 * BLOCK - 10);
        assert_eq!(c.ahead(50 * BLOCK), 0);
    }
}
