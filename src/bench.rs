//! A scripted run of remote presses that records how evenly frames reach the
//! screen, so a television can be measured without anyone holding the remote.
pub mod phases;
mod stutter;
use crate::ui::Button as Key;
use serde_json::{json, Value};

struct Step {
    name: &'static str,
    key: Option<Key>,
    count: u32,
    every: f64,
}

#[derive(Default)]
pub struct Scene {
    pub name: &'static str,
    /// Milliseconds between one frame reaching the screen and the next.
    pub gaps: Vec<f32>,
    /// Milliseconds of our own work per frame, before waiting for the display.
    pub work: Vec<f32>,
    pub seconds: f64,
}

pub struct Bench {
    steps: Vec<Step>,
    at: usize,
    sent: u32,
    next: f64,
    began: f64,
    armed_at: Option<f64>,
    /// Presses per sideways scene; 0 = the usual 24 slow and 40 fast.
    moves: u32,
    pub scenes: Vec<Scene>,
    pub done: bool,
}

/// After a scene's last press, frames are still counted for this long.
const SETTLE: f64 = 0.6;

pub fn percentile(sorted: &[f32], p: f32) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    let i = ((sorted.len() - 1) as f32 * p).round() as usize;
    sorted[i.min(sorted.len() - 1)]
}

impl Scene {
    pub fn stats(&self) -> Value {
        let mut g = self.gaps.clone();
        g.sort_by(|a, b| a.total_cmp(b));
        let mut w = self.work.clone();
        w.sort_by(|a, b| a.total_cmp(b));
        let mean = if g.is_empty() { 0.0 } else { g.iter().sum::<f32>() / g.len() as f32 };
        json!({
            "name": self.name, "frames": g.len(), "seconds": (self.seconds * 100.0).round() / 100.0,
            "gap_ms": { "mean": r2(mean), "p50": r2(percentile(&g, 0.5)), "p95": r2(percentile(&g, 0.95)), "p99": r2(percentile(&g, 0.99)), "max": r2(g.last().copied().unwrap_or(0.0)) },
            "late_over_20ms": g.iter().filter(|&&v| v > 20.0).count(),
            "late_over_34ms": g.iter().filter(|&&v| v > 34.0).count(),
            "work_ms": { "p50": r2(percentile(&w, 0.5)), "p95": r2(percentile(&w, 0.95)), "max": r2(w.last().copied().unwrap_or(0.0)) },
        })
    }

    pub fn line(&self) -> String {
        let mut g = self.gaps.clone();
        g.sort_by(|a, b| a.total_cmp(b));
        let late = g.iter().filter(|&&v| v > 20.0).count();
        format!("{:<11} {:>4} frames   p50 {:>5.1}   p95 {:>5.1}   max {:>6.1} ms   late {:>3}", self.name, g.len(), percentile(&g, 0.5), percentile(&g, 0.95), g.last().copied().unwrap_or(0.0), late)
    }
}

fn r2(v: f32) -> f64 {
    (v as f64 * 100.0).round() / 100.0
}

impl Bench {
    /// `moves` presses per sideways scene, so a run can stay inside a short row
    /// (0 = 24 slow and 40 fast).
    pub fn new(moves: u32) -> Bench {
        Bench { steps: Vec::new(), at: 0, sent: 0, next: 0.0, began: 0.0, armed_at: None, moves, scenes: Vec::new(), done: false }
    }

    pub fn running(&self) -> bool {
        !self.steps.is_empty() && !self.done
    }

    /// While keys are being pressed every frame is drawn, so the gaps between
    /// them are the display's rhythm. The idle scene draws only what Home asks for.
    pub fn wants_frames(&self) -> bool {
        self.running() && self.steps[self.at].key.is_some()
    }

    /// Call every loop turn. Starts once Home is `ready` (or after 12 s of
    /// waiting), then returns the presses to make, one at a time.
    pub fn tick(&mut self, now: f64, ready: bool, rows: usize) -> Option<Key> {
        if self.done {
            return None;
        }
        if self.steps.is_empty() {
            let armed = *self.armed_at.get_or_insert(now);
            if rows == 0 || (!ready && now - armed < 12.0) {
                return None;
            }
            let down = (rows.saturating_sub(1)).min(if self.moves > 0 { 3 } else { 5 }) as u32;
            let (slow, fast) = if self.moves > 0 { (self.moves, self.moves) } else { (24, 40) };
            self.steps = vec![
                Step { name: "right", key: Some(Key::Right), count: slow, every: 0.25 },
                Step { name: "left", key: Some(Key::Left), count: slow, every: 0.25 },
                Step { name: "down", key: Some(Key::Down), count: down, every: 0.5 },
                Step { name: "up", key: Some(Key::Up), count: down, every: 0.5 },
                Step { name: "fast-right", key: Some(Key::Right), count: fast, every: 0.07 },
                Step { name: "fast-left", key: Some(Key::Left), count: fast, every: 0.07 },
                Step { name: "idle", key: None, count: 0, every: 2.0 },
            ];
            self.begin(now);
        }
        let step = &self.steps[self.at];
        if self.sent < step.count {
            if now >= self.next {
                self.sent += 1;
                self.next += step.every;
                return step.key;
            }
            return None;
        }
        let rest = if step.key.is_some() { SETTLE } else { step.every };
        let last_press = self.next - if step.count > 0 { step.every } else { 0.0 };
        if now >= last_press + rest {
            if let Some(s) = self.scenes.last_mut() {
                s.seconds = now - self.began;
            }
            self.at += 1;
            if self.at == self.steps.len() {
                self.done = true;
            } else {
                self.begin(now);
            }
        }
        None
    }

    fn begin(&mut self, now: f64) {
        self.sent = 0;
        self.next = now;
        self.began = now;
        self.scenes.push(Scene { name: self.steps[self.at].name, ..Scene::default() });
    }

    /// Records a frame shown while a scene runs. `gap` is None for the first frame after a pause in drawing.
    pub fn frame(&mut self, gap: Option<f32>, work: f32, moving: bool) {
        stutter::frame(gap, work, moving);
        if !self.running() {
            return;
        }
        if let Some(s) = self.scenes.last_mut() {
            if let Some(g) = gap {
                s.gaps.push(g);
            }
            s.work.push(work);
        }
    }

    pub fn report(&self) -> Value {
        Value::Array(self.scenes.iter().map(Scene::stats).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles() {
        let v: Vec<f32> = (1..=100).map(|i| i as f32).collect();
        assert_eq!(percentile(&v, 0.5), 51.0);
        assert_eq!(percentile(&v, 0.99), 99.0);
        assert_eq!(percentile(&[], 0.5), 0.0);
    }

    #[test]
    fn a_run_presses_every_key_and_ends() {
        let mut b = Bench::new(0);
        let (mut now, mut keys) = (0.0, Vec::new());
        while !b.done && now < 120.0 {
            if let Some(k) = b.tick(now, true, 3) {
                keys.push(k);
            }
            b.frame(Some(16.7), 1.0, false);
            now += 1.0 / 60.0;
        }
        assert!(b.done);
        assert_eq!(keys.iter().filter(|k| **k == Key::Right).count(), 64);
        assert_eq!(keys.iter().filter(|k| **k == Key::Down).count(), 2);
        assert_eq!(b.scenes.len(), 7);
        assert!(b.scenes.iter().all(|s| !s.gaps.is_empty()));
        assert_eq!(b.scenes.last().unwrap().name, "idle");
    }

    #[test]
    fn a_short_run_stays_inside_the_row() {
        let mut b = Bench::new(14);
        let (mut now, mut keys) = (0.0, Vec::new());
        while !b.done && now < 120.0 {
            if let Some(k) = b.tick(now, true, 13) {
                keys.push(k);
            }
            now += 1.0 / 60.0;
        }
        assert_eq!(keys.iter().filter(|k| **k == Key::Right).count(), 28);
        assert_eq!(keys.iter().filter(|k| **k == Key::Left).count(), 28);
        assert_eq!(keys.iter().filter(|k| **k == Key::Down).count(), 3);
    }

    #[test]
    fn it_waits_for_rows() {
        let mut b = Bench::new(0);
        assert!(b.tick(0.0, false, 0).is_none());
        assert!(!b.running());
        assert!(b.tick(1.0, true, 2).is_some());
        assert!(b.running());
    }
}
