//! Pictures are fetched, decoded and sized on worker threads; the frame loop
//! only ever copies finished pixels to the GPU.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};

pub struct Picture {
    pub w: u32,
    pub h: u32,
    /// Three bytes a pixel, or four for a picture that keeps its transparency (a title's logo).
    pub rgb: Vec<u8>,
    pub ch: usize,
}

impl Picture {
    /// The GPU format of its bytes.
    pub fn format(&self) -> crate::gl::Enum {
        if self.ch == 4 { crate::gl::RGBA } else { crate::gl::RGB }
    }
}

pub enum Reply {
    Ready(u64, Picture),
    /// Not loaded: the request went stale while waiting (`true`, ask again when wanted) or failed.
    Missed(u64, bool),
}

struct Job {
    /// Which screen asked, and its own key for the picture.
    owner: u64,
    key: u64,
    url: String,
    w: u32,
    h: u32,
    logo: bool,
    stamp: u64,
    reply: Sender<Reply>,
}

#[derive(Default)]
struct Queue {
    waiting: Vec<Job>,
    /// Requests a worker is fetching right now: asking again must not start a second fetch.
    flying: Vec<(u64, u64)>,
}

struct Shared {
    jobs: Mutex<Queue>,
    wake: Condvar,
    stamp: AtomicU64,
}

/// A waiting request nobody has asked about for this many frames is dropped.
const STALE_FRAMES: u64 = 90;

/// The worker pool. Each screen takes its own `Pictures` from it, so a reply
/// always reaches the screen that asked and a closed screen's replies are dropped.
#[derive(Clone)]
pub struct Loader {
    shared: Arc<Shared>,
    next_owner: Arc<AtomicU64>,
}

pub struct Pictures {
    shared: Arc<Shared>,
    owner: u64,
    tx: Sender<Reply>,
    rx: Receiver<Reply>,
}

impl Loader {
    pub fn new(workers: usize, agent: ureq::Agent) -> Loader {
        let shared = Arc::new(Shared { jobs: Mutex::new(Queue::default()), wake: Condvar::new(), stamp: AtomicU64::new(0) });
        for _ in 0..workers {
            let (shared, agent) = (shared.clone(), agent.clone());
            std::thread::spawn(move || work(shared, agent));
        }
        Loader { shared, next_owner: Arc::new(AtomicU64::new(1)) }
    }

    pub fn pictures(&self) -> Pictures {
        let (tx, rx) = channel();
        Pictures { shared: self.shared.clone(), owner: self.next_owner.fetch_add(1, Ordering::Relaxed), tx, rx }
    }

    /// Once a frame.
    pub fn tick(&self) {
        self.shared.stamp.fetch_add(1, Ordering::Relaxed);
    }
}

impl Pictures {
    /// Asks for `url` cut to cover `w` x `h`. Asking again each frame keeps a waiting request alive and at the front.
    pub fn want(&self, key: u64, url: &str, w: u32, h: u32) {
        self.ask(key, url, w, h, false);
    }

    /// Asks for a logo: the whole picture fitted inside `w` x `h`, its transparency kept.
    pub fn want_logo(&self, key: u64, url: &str, w: u32, h: u32) {
        self.ask(key, url, w, h, true);
    }

    fn ask(&self, key: u64, url: &str, w: u32, h: u32, logo: bool) {
        let stamp = self.shared.stamp.load(Ordering::Relaxed);
        let mut q = self.shared.jobs.lock().unwrap();
        if q.flying.contains(&(self.owner, key)) {
            return;
        }
        if let Some(j) = q.waiting.iter_mut().find(|j| j.owner == self.owner && j.key == key) {
            j.stamp = stamp;
            return;
        }
        q.waiting.push(Job { owner: self.owner, key, url: url.to_string(), w, h, logo, stamp, reply: self.tx.clone() });
        self.shared.wake.notify_one();
    }

    pub fn poll(&self) -> Option<Reply> {
        self.rx.try_recv().ok()
    }
}

fn work(shared: Arc<Shared>, agent: ureq::Agent) {
    crate::ui::background();
    loop {
        let job = {
            let mut q = shared.jobs.lock().unwrap();
            loop {
                // Newest wish first: what is on screen now beats what scrolled past.
                if let Some(i) = (0..q.waiting.len()).max_by_key(|&i| q.waiting[i].stamp) {
                    let job = q.waiting.swap_remove(i);
                    q.flying.push((job.owner, job.key));
                    break job;
                }
                q = shared.wake.wait(q).unwrap();
            }
        };
        let now = shared.stamp.load(Ordering::Relaxed);
        let reply = if job.stamp + STALE_FRAMES < now {
            Reply::Missed(job.key, true)
        } else {
            match fetch(&agent, &job.url).and_then(|b| if job.logo { decode_logo(&b, job.w, job.h) } else { decode(&b, job.w, job.h) }) {
                Some(pic) => Reply::Ready(job.key, pic),
                None => Reply::Missed(job.key, false),
            }
        };
        shared.jobs.lock().unwrap().flying.retain(|k| *k != (job.owner, job.key));
        // The screen that asked may have closed meanwhile: its reply is simply dropped.
        let _ = job.reply.send(reply);
    }
}

/// Runs a request again (three tries in all) when it got no answer at all: on
/// the television a connection made alongside others now and then fails with a
/// bare system error, and the next try goes through. A refusal (a status) is an
/// answer and is not retried.
pub fn with_retry<T>(mut ask: impl FnMut() -> Result<T, ureq::Error>) -> Result<T, ureq::Error> {
    static TOLD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let mut tries = 0;
    loop {
        match ask() {
            Err(ureq::Error::Io(e)) if tries < 2 => {
                tries += 1;
                // The first few go to the log (the error names no address).
                if TOLD.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 6 {
                    crate::log(&format!("network: a connection failed ({e}), trying again"));
                }
                std::thread::sleep(std::time::Duration::from_millis(180 * tries));
            }
            other => return other,
        }
    }
}

pub fn fetch(agent: &ureq::Agent, url: &str) -> Option<Vec<u8>> {
    let mut resp = match with_retry(|| agent.get(url).call()) {
        Ok(r) => r,
        Err(e) => {
            if std::env::var_os("NEBULA_DEBUG").is_some() {
                eprintln!("nebula-native: {url}: {e}");
            }
            return None;
        }
    };
    resp.body_mut().with_config().limit(24 * 1024 * 1024).read_to_vec().ok()
}

pub fn decode(bytes: &[u8], w: u32, h: u32) -> Option<Picture> {
    let img = image::load_from_memory(bytes).ok()?.to_rgb8();
    Some(cover(img.width(), img.height(), img.as_raw(), w, h))
}

/// A logo fitted inside `w` x `h` (never enlarged), with its transparency.
pub fn decode_logo(bytes: &[u8], w: u32, h: u32) -> Option<Picture> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let k = (w as f64 / img.width().max(1) as f64).min(h as f64 / img.height().max(1) as f64).min(1.0);
    let (ow, oh) = (((img.width() as f64 * k) as u32).max(1), ((img.height() as f64 * k) as u32).max(1));
    let out = if (ow, oh) == (img.width(), img.height()) { img } else { image::imageops::resize(&img, ow, oh, image::imageops::FilterType::Triangle) };
    Some(Picture { w: ow, h: oh, rgb: out.into_raw(), ch: 4 })
}

/// Crops the middle of the source to the wanted shape and scales it down by
/// averaging. A source smaller than wanted is kept as it is (the GPU enlarges it).
fn cover(sw: u32, sh: u32, src: &[u8], tw: u32, th: u32) -> Picture {
    let (tw, th) = (tw.max(1) as u64, th.max(1) as u64);
    let (sw64, sh64) = (sw as u64, sh as u64);
    // The largest centred part of the source with the target's proportions.
    let (cw, ch) = if sw64 * th > sh64 * tw { ((sh64 * tw / th).max(1), sh64) } else { (sw64, (sw64 * th / tw).max(1)) };
    let (cx, cy) = ((sw64 - cw) / 2, (sh64 - ch) / 2);
    let (ow, oh) = if cw < tw { (cw, ch) } else { (tw, th) };
    let mut out = vec![0u8; (ow * oh * 3) as usize];
    for y in 0..oh {
        let (y0, y1) = (cy + y * ch / oh, cy + ((y + 1) * ch / oh).max(y * ch / oh + 1));
        for x in 0..ow {
            let (x0, x1) = (cx + x * cw / ow, cx + ((x + 1) * cw / ow).max(x * cw / ow + 1));
            let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
            for yy in y0..y1 {
                let row = ((yy * sw64 + x0) * 3) as usize;
                for px in src[row..row + ((x1 - x0) * 3) as usize].chunks_exact(3) {
                    r += px[0] as u32;
                    g += px[1] as u32;
                    b += px[2] as u32;
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            let o = ((y * ow + x) * 3) as usize;
            out[o] = (r / n) as u8;
            out[o + 1] = (g / n) as u8;
            out[o + 2] = (b / n) as u8;
        }
    }
    Picture { w: ow as u32, h: oh as u32, rgb: out, ch: 3 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_crops_and_averages() {
        // 4x2 source, left half black and right half white, cut to a 2x2 square: the middle 2 columns.
        let mut src = Vec::new();
        for _ in 0..2 {
            for x in 0..4 {
                let v = if x < 2 { 0 } else { 255 };
                src.extend_from_slice(&[v, v, v]);
            }
        }
        let p = cover(4, 2, &src, 2, 2);
        assert_eq!((p.w, p.h), (2, 2));
        assert_eq!(&p.rgb[0..3], &[0, 0, 0]);
        assert_eq!(&p.rgb[3..6], &[255, 255, 255]);
    }

    #[test]
    fn cover_halves_by_averaging() {
        let src: Vec<u8> = [[0u8; 3], [100; 3], [0; 3], [100; 3]].concat();
        let p = cover(2, 2, &src, 1, 1);
        assert_eq!(p.rgb, vec![50, 50, 50]);
    }

    #[test]
    fn cover_keeps_a_small_source() {
        let src = vec![9u8; 3 * 3 * 3];
        let p = cover(3, 3, &src, 30, 30);
        assert_eq!((p.w, p.h), (3, 3));
    }
}
