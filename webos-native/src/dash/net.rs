//! The engine's fetching: the manifest and the pieces, with the patience a
//! stream needs, and pieces fetched a few ahead of need, each on a thread of
//! its own, so that picture and sound arrive side by side.
use super::mpd::{self, Seg};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use super::abr::Meter;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// "Wed, 25 Nov 2026 10:19:37 GMT" as seconds since 1970 (a server's clock, to correct this device's).
pub fn http_date(text: &str) -> Option<f64> {
    let p: Vec<&str> = text.split_whitespace().collect();
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"].iter().position(|m| Some(m) == p.get(2))? + 1;
    mpd::moment(&format!("{}-{month:02}-{:0>2}T{}", p.get(3)?, p.get(1)?, p.get(4)?))
}

pub struct Net {
    pub agent: ureq::Agent,
    pub headers: Vec<(String, String)>,
    /// HLS keys fetched so far, by their address (each is fetched once).
    pub keys: Mutex<HashMap<String, [u8; 16]>>,
}

impl Net {
    pub fn new(agent: ureq::Agent, headers: Vec<(String, String)>) -> Net {
        Net { agent, headers, keys: Mutex::new(HashMap::new()) }
    }

    /// Opens what an HLS playlist sealed with AES-128. False when its key did not come.
    pub fn open(&self, bytes: &mut Vec<u8>, sealed: &mpd::Sealed) -> bool {
        let known = self.keys.lock().ok().and_then(|k| k.get(&sealed.key).copied());
        let Some(key) = known.or_else(|| {
            let key: [u8; 16] = self.get(&sealed.key)?.0.try_into().ok()?;
            if let Ok(mut k) = self.keys.lock() {
                k.insert(sealed.key.clone(), key);
            }
            Some(key)
        }) else {
            return false;
        };
        crate::ahead::relay::open_sealed(bytes, &key, &sealed.iv);
        true
    }

    /// Fetches an address whole: its bytes and what the server's clock said.
    pub fn get(&self, url: &str) -> Option<(Vec<u8>, Option<f64>)> {
        self.stretch(url, None)
    }

    /// Fetches an address, or the stretch of it between two bytes.
    pub fn stretch(&self, url: &str, range: Option<(u64, u64)>) -> Option<(Vec<u8>, Option<f64>)> {
        self.ask(url, range, 1)
    }

    /// `rounds`: how many times the waits are gone through (a film waits twice for a piece). A server's plain no
    /// ends it whatever is left: before, a film asked a second time for a piece its server had just refused.
    fn ask(&self, url: &str, range: Option<(u64, u64)>, rounds: usize) -> Option<(Vec<u8>, Option<f64>)> {
        for _ in 0..rounds {
            // A piece that does not come is asked for again for about twelve seconds: a drop in the line is ridden out.
            for (attempt, wait) in [300u64, 600, 1000, 2000, 3000, 5000, 0].into_iter().enumerate() {
                let asked = crate::images::with_retry(|| {
                    let mut req = self.agent.get(url);
                    if let Some((from, to)) = range {
                        req = req.header("Range", format!("bytes={from}-{to}"));
                    }
                    for (k, v) in &self.headers {
                        req = req.header(k.as_str(), v.as_str());
                    }
                    req.call()
                });
                if let Ok(mut resp) = asked {
                    if resp.status().is_success() {
                        let date = resp.headers().get("date").and_then(|v| v.to_str().ok()).and_then(http_date);
                        if let Ok(body) = resp.body_mut().with_config().limit(96 << 20).read_to_vec() {
                            return Some((body, date));
                        }
                    } else if matches!(resp.status().as_u16(), 401 | 403 | 404 | 410) {
                        return None;
                    }
                }
                if wait == 0 {
                    break;
                }
                if attempt == 2 {
                    crate::log("dash: a piece is slow to come, still asking");
                }
                std::thread::sleep(Duration::from_millis(wait));
            }
        }
        None
    }
}

/// How many pieces of one stream are fetched at a time: the one needed and those after it.
pub const AT_ONCE: usize = 3;

pub enum Got {
    /// Still on its way.
    Coming,
    Here(Vec<u8>),
    /// It did not come.
    Lost,
}

/// Pieces on their way, by stream and number.
pub struct Fetches {
    net: Arc<Net>,
    going: HashMap<(u32, u64), Receiver<Option<Vec<u8>>>>,
    meter: Arc<Mutex<Meter>>,
    since: Instant,
}

impl Fetches {
    pub fn new(net: Arc<Net>) -> Fetches {
        Fetches { net, going: HashMap::new(), meter: Arc::default(), since: Instant::now() }
    }

    /// Starts fetching a piece unless it is already on its way. `patient`: asked for a second time
    /// when it fails (a film waits for its pieces; a live stream moves on to the next).
    pub fn want(&mut self, lane: u32, seg: &Seg, patient: bool) {
        if self.going.contains_key(&(lane, seg.number)) {
            return;
        }
        let (tx, rx) = channel();
        let (net, url, range, sealed) = (self.net.clone(), seg.url.clone(), seg.range, seg.sealed.clone());
        let (number, meter, since) = (seg.number, self.meter.clone(), self.since);
        std::thread::spawn(move || {
            let began = Instant::now();
            let mut got = net.ask(&url, range, if patient { 2 } else { 1 });
            if let (Some(s), Some((bytes, _))) = (&sealed, got.as_mut()) {
                if !net.open(bytes, s) {
                    got = None;
                }
            }
            // Development: a line no faster than this many kilobytes a second for each fetch.
            if let (Some(slow), Some((bytes, _))) = (std::env::var("NEBULA_DASH_SLOW").ok().and_then(|v| v.parse::<f64>().ok()), &got) {
                std::thread::sleep(Duration::from_secs_f64((bytes.len() as f64 / 1024.0 / slow - began.elapsed().as_secs_f64()).max(0.0)));
            }
            if let (Some((bytes, _)), Ok(mut m)) = (&got, meter.lock()) {
                m.note(began.duration_since(since).as_secs_f64(), since.elapsed().as_secs_f64(), bytes.len() as u64);
            }
            // A slow piece is worth a line (never its address): this is where a stream's stalls come from.
            let took = began.elapsed().as_secs_f64();
            if took > 4.0 || got.is_none() || std::env::var_os("NEBULA_DASH_TRACE").is_some() {
                crate::log(&format!("dash: piece {number} of stream {lane} {} after {took:.1} s", got.as_ref().map_or("did not come".to_string(), |(b, _)| format!("came ({} KB)", b.len() >> 10))));
            }
            let _ = tx.send(got.map(|(bytes, _)| bytes));
        });
        self.going.insert((lane, seg.number), rx);
    }

    /// The piece, when it has arrived.
    pub fn take(&mut self, lane: u32, number: u64) -> Got {
        let got = match self.going.get(&(lane, number)).map(|rx| rx.try_recv()) {
            Some(Err(TryRecvError::Empty)) => return Got::Coming,
            Some(Ok(Some(bytes))) => Got::Here(bytes),
            _ => Got::Lost,
        };
        self.going.remove(&(lane, number));
        // Anything older was passed over.
        self.going.retain(|(l, n), _| *l != lane || *n > number);
        got
    }

    /// What the line carried lately, in bits a second.
    pub fn rate(&self) -> Option<f64> {
        self.meter.lock().ok().and_then(|m| m.rate())
    }

    /// Forgets what is on its way under one name (the picture changed quality).
    pub fn forget(&mut self, lane: u32) {
        self.going.retain(|(l, _), _| *l != lane);
    }

    /// Forgets everything on its way (a jump: it belongs to another place).
    pub fn clear(&mut self) {
        self.going.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_refused_piece_is_asked_for_once_even_by_a_film() {
        // A server that says no to everything, and counts how often it was asked.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/piece.m4s", listener.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let counted = hits.clone();
        std::thread::spawn(move || {
            for mut sock in listener.incoming().flatten() {
                let _ = sock.read(&mut [0u8; 2048]);
                counted.fetch_add(1, Ordering::Relaxed);
                let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        });
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        assert!(Net::new(agent, Vec::new()).ask(&url, None, 2).is_none());
        assert_eq!(hits.load(Ordering::Relaxed), 1, "a plain no is not asked about again");
    }
}
