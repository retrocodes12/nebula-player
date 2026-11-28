//! Development (`NEBULA_PHASES=1`): how long the app's own side of a frame takes, split into its parts and
//! without the GPU's (the frame's drawing is only recorded here; the GPU gets it at the flush). On a computer
//! under a software renderer the GPU's part says nothing about a TV, this part does: the same code runs there.
use std::time::Instant;

#[derive(Default)]
pub struct Phases {
    on: bool,
    since: Option<Instant>,
    /// (update, pump, draw) in ms: the most in a frame and the sum, over `frames` frames.
    most: [f32; 3],
    sum: [f32; 3],
    frames: u32,
    /// Frames actually drawn (the rest of the loop's turns found nothing to draw).
    drawn: u32,
    /// The most times the screen's area was painted in one frame (1 = every pixel once).
    over: f64,
}

impl Phases {
    pub fn new() -> Phases {
        Phases { on: std::env::var_os("NEBULA_PHASES").is_some(), ..Phases::default() }
    }

    /// Times `f` as part `i` (0 update, 1 pump, 2 draw).
    pub fn time<T>(&mut self, i: usize, f: impl FnOnce() -> T) -> T {
        if !self.on {
            return f();
        }
        let t = Instant::now();
        let out = f();
        let ms = t.elapsed().as_secs_f32() * 1000.0;
        self.most[i] = self.most[i].max(ms);
        self.sum[i] += ms;
        if i == 0 {
            self.frames += 1;
        }
        if i == 2 {
            self.drawn += 1;
        }
        let since = *self.since.get_or_insert_with(Instant::now);
        if since.elapsed().as_secs_f32() >= 2.0 && self.frames > 0 {
            let n = self.frames as f32;
            crate::log(&format!("phases: update {:.2}/{:.2} ms, pump {:.2}/{:.2} ms, draw {:.2}/{:.2} ms (mean/most over {} turns, {} drawn), painted up to {:.1} screens a frame", self.sum[0] / n, self.most[0], self.sum[1] / n, self.most[1], self.sum[2] / n, self.most[2], self.frames, self.drawn, self.over));
            *self = Phases { on: true, ..Phases::default() };
        }
        out
    }

    /// The last frame painted the screen's area this many times over.
    pub fn painted(&mut self, screens: f64) {
        self.over = self.over.max(screens);
    }
}
