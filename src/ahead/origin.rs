//! The stream's own server: finding out what it is, and fetching stretches of it.
use std::io::Read;
use std::sync::Mutex;
use std::time::Duration;
use ureq::ResponseExt;

pub struct Origin {
    /// The address as the add-on gave it.
    pub first: String,
    /// Where it led after redirects: stretches are asked for here.
    now: Mutex<String>,
    /// Headers the add-on says the stream's server wants.
    pub headers: Vec<(String, String)>,
    agent: ureq::Agent,
}

#[derive(Clone, Debug)]
pub struct Probe {
    pub len: u64,
    /// What the server calls the file ("video/x-matroska").
    pub kind: String,
    /// The server hands out stretches (without that there is nothing to cache).
    pub ranges: bool,
    /// A playlist or a manifest, not a media file: the player must read it itself.
    pub playlist: bool,
}

pub enum Fail {
    /// The address no longer answers (a link that ran out): it has to be looked up again.
    Gone,
    /// The server will not take another connection now.
    Busy,
    Other,
}

/// "bytes 0-0/1234" → 1234.
fn total_of(content_range: &str) -> Option<u64> {
    content_range.rsplit('/').next()?.trim().parse().ok()
}

impl Origin {
    pub fn new(url: &str, headers: Vec<(String, String)>) -> Origin {
        // Its own agent: a stretch of a film may take longer than any page, so only connecting and the first answer are timed.
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(12))).timeout_recv_response(Some(Duration::from_secs(20))).timeout_recv_body(Some(Duration::from_secs(45))).http_status_as_error(false).user_agent("Nebula").build().into();
        Origin { first: url.to_string(), now: Mutex::new(url.to_string()), headers, agent }
    }

    /// Where the address led after its redirects (the address itself until the first look).
    pub fn now(&self) -> String {
        self.now.lock().map(|u| u.clone()).unwrap_or_else(|_| self.first.clone())
    }

    fn ask(&self, url: &str, range: &str) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        crate::images::with_retry(|| {
            let mut req = self.agent.get(url).header("Range", range);
            for (k, v) in &self.headers {
                req = req.header(k.as_str(), v.as_str());
            }
            req.call()
        })
    }

    /// Asks for the stream's first byte to learn its length and where it really lives.
    pub fn probe(&self) -> Result<Probe, String> {
        let mut resp = self.ask(&self.first, "bytes=0-15").map_err(|e| match e {
            // Only the kind of failure is told: an address may hold the viewer's key.
            ureq::Error::Io(io) => format!("the stream's server did not answer: {io}"),
            ureq::Error::Timeout(_) => "the stream's server took too long".to_string(),
            ureq::Error::HostNotFound => "the stream's server was not found".to_string(),
            other => format!("the stream's server did not answer ({})", std::any::type_name_of_val(&other).rsplit("::").next().unwrap_or("")),
        })?;
        let status = resp.status().as_u16();
        let header = |name: &str| resp.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let kind = header("content-type").to_lowercase();
        let path = self.first.split(['?', '#']).next().unwrap_or("").to_lowercase();
        if let Ok(mut now) = self.now.lock() {
            *now = resp.get_uri().to_string();
        }
        let (range, length) = (header("content-range"), header("content-length"));
        // A playlist whatever its name and type say: its first bytes are "#EXTM3U" (a DASH list starts "<?xml" or "<MPD").
        let first = if status == 206 { resp.body_mut().with_config().limit(64).read_to_vec().unwrap_or_default() } else { Vec::new() };
        let playlist = kind.contains("mpegurl") || kind.contains("dash+xml") || path.ends_with(".m3u8") || path.ends_with(".mpd") || first.starts_with(b"#EXTM3U");
        match status {
            206 => Ok(Probe { kind: kind.clone(), len: total_of(&range).unwrap_or(0), ranges: total_of(&range).is_some_and(|l| l > 0), playlist }),
            200 => Ok(Probe { kind: kind.clone(), len: length.parse().unwrap_or(0), ranges: false, playlist }),
            code => Err(format!("the stream's server answered {code}")),
        }
    }

    /// Fetches bytes `from..=to` and hands them on as they come; `sink` says whether to go on.
    pub fn fetch(&self, from: u64, to: u64, mut sink: impl FnMut(&[u8]) -> bool) -> Result<(), Fail> {
        let url = self.now.lock().map(|u| u.clone()).unwrap_or_default();
        let mut resp = self.ask(&url, &format!("bytes={from}-{to}")).map_err(|_| Fail::Other)?;
        match resp.status().as_u16() {
            206 => {}
            401 | 403 | 404 | 410 => return Err(Fail::Gone),
            429 | 503 | 509 => return Err(Fail::Busy),
            _ => return Err(Fail::Other),
        }
        let mut reader = resp.body_mut().as_reader();
        let mut buf = vec![0u8; 64 * 1024];
        let mut left = to - from + 1;
        while left > 0 {
            let want = buf.len().min(left as usize);
            match reader.read(&mut buf[..want]) {
                Ok(0) | Err(_) => return Err(Fail::Other),
                Ok(n) => {
                    left -= n as u64;
                    if !sink(&buf[..n]) {
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_length_is_read_from_a_stretchs_answer() {
        assert_eq!(total_of("bytes 0-0/1234"), Some(1234));
        assert_eq!(total_of("bytes 0-0/*"), None);
        assert_eq!(total_of(""), None);
    }
}
