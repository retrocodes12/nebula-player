//! A file's picture subtitles on screen: the display sets around the playhead
//! read in the background (from just behind it to a minute and a half ahead),
//! put together, and drawn over the picture where the file places them.
use super::PlayerScreen;
use crate::inner::{mkv, pgs, Source};
use crate::render::Renderer;
use crate::ui::Services;
use std::collections::BTreeMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

const AHEAD: f64 = 90.0;
const KEEP_BEHIND: usize = 24;

pub(super) struct Pictures {
    track: mkv::Track,
    scale: u64,
    sets: BTreeMap<usize, Option<pgs::Set>>,
    asked: std::collections::HashSet<usize>,
    ask: Sender<Vec<usize>>,
    got: Receiver<(usize, Option<pgs::Set>)>,
    /// What is drawn: the screen's key, its texture, its place (x, y, w, h as parts of the screen).
    drawn: Option<(usize, u32, [f32; 4])>,
    next: Option<(usize, Option<pgs::Screen>)>,
}

impl Pictures {
    pub fn start(src: Arc<Source>, track: mkv::Track, scale: u64) -> Pictures {
        let (ask, asks) = channel::<Vec<usize>>();
        let (give, got) = channel();
        let t = track.clone();
        // One batch at a time, two pieces side by side: the stream itself is being read from the same server.
        std::thread::spawn(move || {
            crate::ui::background();
            while let Ok(batch) = asks.recv() {
                for pair in batch.chunks(2) {
                    let found: Vec<(usize, Option<pgs::Set>)> = std::thread::scope(|sc| {
                        let jobs: Vec<_> = pair.iter().map(|i| sc.spawn(|| (*i, crate::inner::read_set(&src, &t, *i)))).collect();
                        jobs.into_iter().filter_map(|j| j.join().ok()).collect()
                    });
                    for f in found {
                        if give.send(f).is_err() {
                            return;
                        }
                    }
                }
            }
        });
        Pictures { track, scale, sets: BTreeMap::new(), asked: Default::default(), ask, got, drawn: None, next: None }
    }

    fn secs(&self, i: usize) -> f64 {
        self.track.points.get(i).map_or(0.0, |p| p.t as f64 * self.scale as f64 / 1e9)
    }

    /// The point at or before `at` seconds.
    fn at(&self, at: f64) -> Option<usize> {
        self.track.points.partition_point(|p| p.t as f64 * self.scale as f64 / 1e9 <= at).checked_sub(1)
    }

    /// Takes in what was read, asks for what is near, and works out what the screen shows at `now` seconds.
    pub fn tick(&mut self, now: f64) {
        while let Ok((i, s)) = self.got.try_recv() {
            self.sets.insert(i, s);
        }
        let Some(i) = self.at(now) else {
            self.next = (self.drawn.is_some()).then_some((usize::MAX, None));
            return;
        };
        // Keep what is near; let go of what is far behind.
        let keep_from = i.saturating_sub(KEEP_BEHIND);
        self.sets.retain(|j, _| *j >= keep_from);
        self.asked.retain(|j| *j >= keep_from);
        let mut want: Vec<usize> = Vec::new();
        let shown = pgs::compose(&self.sets, i);
        if let pgs::Shown::Wait(j) = &shown {
            want.push(*j);
        }
        let end = now + AHEAD;
        for j in i.saturating_sub(2)..self.track.points.len() {
            if want.len() >= 12 || (j > i + 1 && self.secs(j) > end) {
                break;
            }
            want.push(j);
        }
        want.retain(|j| !self.sets.contains_key(j) && self.asked.insert(*j));
        if !want.is_empty() {
            let _ = self.ask.send(want);
        }
        // A set left up for a minute is one whose clearing set the file never indexed.
        let late = now - self.secs(i) > 60.0;
        let key = i;
        match shown {
            pgs::Shown::Show(sc) if !late => {
                if self.drawn.as_ref().map(|d| d.0) != Some(key) {
                    self.next = Some((key, Some(sc)));
                }
            }
            pgs::Shown::Wait(_) => {}
            _ => {
                if self.drawn.is_some() {
                    self.next = Some((usize::MAX, None));
                }
            }
        }
    }

    /// Puts a new screen on the GPU (and lets the old one go). True when what is drawn changed.
    pub fn upload(&mut self, r: &mut Renderer) -> bool {
        let Some((key, screen)) = self.next.take() else { return false };
        if let Some((_, tex, _)) = self.drawn.take() {
            r.delete_texture(tex);
        }
        if let Some(sc) = screen {
            let tex = r.texture(sc.pw as i32, sc.ph as i32, crate::gl::RGBA, Some(&sc.rgba));
            let (w, h) = (sc.w as f32, sc.h as f32);
            self.drawn = Some((key, tex, [sc.x as f32 / w, sc.y as f32 / h, sc.pw as f32 / w, sc.ph as f32 / h]));
        }
        true
    }

    pub fn draw(&self, r: &mut Renderer, sw: f32, sh: f32) {
        if let Some((_, tex, [x, y, w, h])) = self.drawn {
            r.image(tex, x * sw, y * sh, w * sw, h * sh, 0.0, [0.0, 0.0, 1.0, 1.0], [255, 255, 255, 255]);
        }
    }

    pub fn close(&mut self, r: &mut Renderer) {
        if let Some((_, tex, _)) = self.drawn.take() {
            r.delete_texture(tex);
        }
    }
}

impl PlayerScreen {
    pub(super) fn tick_pictures(&mut self, sv: &Services) {
        let now = (self.live_ms(sv.now) - self.subs.offset) as f64 / 1000.0;
        if let Some(p) = &mut self.own.pictures {
            p.tick(now);
        }
        // Seekr is asked once per play, as soon as a film's or an episode's length is known.
        if let (false, false, Some(dur)) = (self.own.seekr_asked, self.live, self.dur_ms.filter(|d| *d > 60_000)) {
            self.own.seekr_asked = true;
            self.own.seekr = crate::seekr::query(&self.play.watch.kind, &self.play.watch.id).and_then(|q| crate::seekr::Seekr::start(q, dur));
        }
    }
}
