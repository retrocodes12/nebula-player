//! A screen's pictures: asked for by a key, decoded on the workers, copied to
//! the GPU a little each frame, and given back when the screen closes.
use crate::images::{Loader, Picture, Pictures, Reply};
use crate::render::Renderer;
use std::collections::{HashMap, VecDeque};

enum Slot {
    Asked,
    Ready { tex: u32, at: f32, used: u64, wh: (u32, u32) },
    Failed,
}

pub struct Pics {
    chan: Pictures,
    slots: HashMap<u64, Slot>,
    uploads: VecDeque<(u64, Picture, u32, u32)>,
    last_ready: f32,
}

/// Pixels sent to the GPU in one frame at most, so a big picture never costs a frame.
const UPLOAD_BUDGET: i64 = 700_000;

impl Pics {
    pub fn new(loader: &Loader) -> Pics {
        Pics { chan: loader.pictures(), slots: HashMap::new(), uploads: VecDeque::new(), last_ready: -1.0 }
    }

    /// Asks for a picture once; asking again while it waits keeps the request fresh.
    pub fn want(&mut self, key: u64, url: &str, w: u32, h: u32) {
        self.ask(key, url, w, h, false);
    }

    /// Asks for a logo: the whole picture fitted inside `w` × `h`, its transparency kept.
    pub fn want_logo(&mut self, key: u64, url: &str, w: u32, h: u32) {
        self.ask(key, url, w, h, true);
    }

    /// A ready picture's size in pixels.
    pub fn size(&self, key: u64) -> Option<(u32, u32)> {
        match self.slots.get(&key) {
            Some(Slot::Ready { wh, .. }) => Some(*wh),
            _ => None,
        }
    }

    fn ask(&mut self, key: u64, url: &str, w: u32, h: u32, logo: bool) {
        if url.is_empty() {
            self.slots.entry(key).or_insert(Slot::Failed);
            return;
        }
        match self.slots.get(&key) {
            None | Some(Slot::Asked) => {
                if logo {
                    self.chan.want_logo(key, url, w, h);
                } else {
                    self.chan.want(key, url, w, h);
                }
                self.slots.insert(key, Slot::Asked);
            }
            _ => {}
        }
    }

    /// The texture for `key` and how far its fade-in has come, once it is on the GPU.
    pub fn get(&mut self, key: u64, now: f32, frame: u64) -> Option<(u32, f32)> {
        match self.slots.get_mut(&key) {
            Some(Slot::Ready { tex, at, used, .. }) => {
                *used = frame;
                Some((*tex, ((now - *at) / 0.25).clamp(0.0, 1.0)))
            }
            _ => None,
        }
    }

    /// Takes finished pictures and feeds the GPU within the frame's budget. True when a picture became ready.
    pub fn pump(&mut self, r: &mut Renderer, now: f32, frame: u64) -> bool {
        while let Some(reply) = self.chan.poll() {
            match reply {
                Reply::Ready(key, pic) if matches!(self.slots.get(&key), Some(Slot::Asked)) => self.uploads.push_back((key, pic, 0, 0)),
                Reply::Ready(..) => {}
                Reply::Missed(key, stale) => {
                    if matches!(self.slots.get(&key), Some(Slot::Asked)) {
                        if stale {
                            self.slots.remove(&key);
                        } else {
                            self.slots.insert(key, Slot::Failed);
                        }
                    }
                }
            }
        }
        let (mut budget, mut changed) = (UPLOAD_BUDGET, false);
        while budget > 0 {
            let Some((key, pic, tex, row)) = self.uploads.front_mut() else { break };
            let per_row = pic.w as usize * pic.ch;
            // Whole, in one call (see `home.rs`: a TV's driver kept only the last of several partial uploads).
            if *tex == 0 {
                *tex = r.texture(pic.w as i32, pic.h as i32, pic.format(), Some(&pic.rgb));
            }
            *row = pic.h;
            budget -= (pic.h as usize * per_row) as i64;
            if *row < pic.h {
                break;
            }
            let (key, tex, wh) = (*key, *tex, (pic.w, pic.h));
            self.uploads.pop_front();
            if matches!(self.slots.get(&key), Some(Slot::Asked)) {
                self.slots.insert(key, Slot::Ready { tex, at: now, used: frame, wh });
                self.last_ready = now;
                changed = true;
            } else {
                r.delete_texture(tex); // asked for, then dropped while it loaded
            }
        }
        changed
    }

    /// Something is still loading or fading in.
    pub fn busy(&self, now: f32) -> bool {
        !self.uploads.is_empty() || now - self.last_ready < 0.3
    }

    pub fn close(&mut self, r: &mut Renderer) {
        for (_, slot) in self.slots.drain() {
            if let Slot::Ready { tex, .. } = slot {
                r.delete_texture(tex);
            }
        }
        for (_, _, tex, _) in self.uploads.drain(..) {
            if tex != 0 {
                r.delete_texture(tex);
            }
        }
    }
}
