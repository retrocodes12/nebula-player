//! One stream of a DASH presentation (the picture, or the sound) on its way
//! to the television: its pieces decrypted and made into what the way out
//! wants, frames for a decoder fed directly or short pieces of a joined stream.
use super::frames::Frames;
use super::mpd::Rep;
use super::{cenc, es, mp4, Info};
use crate::ahead::Feed;
use std::sync::Arc;

/// One thing made for the television: a short joined piece, or a frame.
pub enum Out {
    /// With whether it is a picture piece that begins with a key frame.
    Bytes(Vec<u8>, bool),
    Frame(es::Frame),
}

/// Where what is made goes.
pub enum Sink {
    Joined(Arc<Feed>),
    Frames(Arc<Frames>),
}

impl Sink {
    pub fn closed(&self) -> bool {
        match self {
            Sink::Joined(f) => f.closed(),
            Sink::Frames(f) => f.closed(),
        }
    }

    pub fn push(&self, out: Out) -> bool {
        match (self, out) {
            (Sink::Joined(f), Out::Bytes(b, key)) => f.push(b, key),
            (Sink::Frames(f), Out::Frame(fr)) => f.push(fr),
            _ => true,
        }
    }

    /// Sends a joined stream's head, which says it lasts `length` seconds. False: it cannot be made of these.
    pub fn head(&self, video_init: &[u8], lanes: &[Lane], length: f64) -> bool {
        let Sink::Joined(feed) = self else { return true };
        mp4::init_of(video_init, &lanes.iter().map(|l| &l.track).collect::<Vec<_>>(), Some(length)).map(|h| feed.set_head(h)).is_some()
    }

    /// Seconds of frames waiting to be played (a joined stream is not measured).
    pub fn held(&self) -> f64 {
        match self {
            Sink::Joined(_) => 0.0,
            Sink::Frames(f) => f.span(),
        }
    }

    pub fn finish(&self) {
        match self {
            Sink::Joined(f) => f.finish(),
            Sink::Frames(f) => f.finish(),
        }
    }
}

pub struct Lane {
    pub rep: Rep,
    pub track: mp4::Track,
    pub key: Option<[u8; 16]>,
    pub id: u32,
    /// The number of the next piece to fetch.
    pub next: u64,
    /// What was made from the pieces fetched and not yet sent: (when each starts in seconds, the thing).
    pub ready: std::collections::VecDeque<(f64, Out)>,
    /// Nothing more will come for this lane.
    pub over: bool,
    /// The name its pieces are fetched under (it changes with the picture's quality).
    pub fetch_as: u32,
    /// Where the last piece taken ended, in seconds.
    pub end: f64,
}

/// How long the joined pieces sent to the television are. A player with small queues needs picture and
/// sound close together in the stream: a few seconds of one before any of the other and it stalls.
const SLICE: f64 = 0.5;

/// A sample's flag for "not a key frame" (`sample_is_non_sync_sample`).
const NOT_KEY: u32 = 0x1_0000;

impl Lane {
    /// Decrypts a fetched segment and makes of it what the way out wants: frames, or short joined pieces.
    pub fn take(&mut self, mut bytes: Vec<u8>, sequence: &mut u32, as_frames: bool) {
        let Some(runs) = mp4::runs(&bytes, &self.track) else { return };
        if let (Some(key), Some(p)) = (&self.key, &self.track.protection) {
            for run in &runs {
                cenc::decrypt(&mut bytes, &run.samples, p, key);
            }
        }
        let scale = self.track.timescale.max(1) as f64;
        for run in runs {
            if as_frames {
                self.ready.extend(es::frames(&bytes, &self.track, &run, self.id == 1).into_iter().map(|f| (f.dts as f64 / 1e9, Out::Frame(f))));
                continue;
            }
            let (mut from, mut time, mut span) = (0usize, run.time, 0u64);
            for (i, s) in run.samples.iter().enumerate() {
                span += s.duration as u64;
                // A slice is closed when it is long enough (or, for samples that tell no duration, after a handful).
                let last = i + 1 == run.samples.len();
                if last || span as f64 / scale >= SLICE || (span == 0 && i + 1 - from >= 12) {
                    let key = self.id == 1 && run.samples[from].flags & NOT_KEY == 0;
                    self.ready.push_back((time as f64 / scale, Out::Bytes(mp4::chunk(&bytes, self.id, *sequence, time, run.version, &run.samples[from..=i]), key)));
                    *sequence += 1;
                    (from, time, span) = (i + 1, time + span, 0);
                }
            }
        }
    }

    /// What a decoder fed with this lane's frames must be told first.
    pub fn told(&self, info: &mut Info) {
        match &self.track.codec {
            mp4::Codec::Avc { .. } | mp4::Codec::Hevc { .. } => {
                let name = if matches!(self.track.codec, mp4::Codec::Avc { .. }) { "H264" } else { "H265" };
                let (w, h) = if self.track.size.0 > 0 { self.track.size } else { (self.rep.width, self.rep.height) };
                info.video = Some((name, w, h));
            }
            mp4::Codec::Aac { kind, channels, plays, .. } => info.audio = Some(("AAC", *channels, *plays, *kind)),
            mp4::Codec::Ac3 => info.audio = Some(("AC3", 6, 48000, 0)),
            mp4::Codec::Eac3 => info.audio = Some(("AC3 PLUS", 6, 48000, 0)),
            mp4::Codec::Other => {}
        }
    }
}
