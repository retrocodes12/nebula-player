//! HLS played through this app. Every playlist is read here and written over:
//! - a server that wants headers the television cannot send (an add-on's
//!   `proxyHeaders`): every address comes back through this app, which fetches
//!   each piece with the headers and hands it on as it arrives;
//! - pieces encrypted with AES-128 (`#EXT-X-KEY:METHOD=AES-128`, the Nebula
//!   Sports add-on's fMP4 channels, init piece included): the key line goes, the
//!   key is fetched once, and each piece is handed on decrypted. The TV's own
//!   player died on these ("pipeline died abnormally", his TV 11-26); the web
//!   player's engine decrypts them itself, as this does now;
//! - anything else (a plain piece, no headers) is fetched by the TV straight from its server.
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ureq::ResponseExt;

pub struct Relay {
    agent: ureq::Agent,
    headers: Vec<(String, String)>,
    /// Keys fetched for this stream, by their address.
    keys: Mutex<HashMap<String, [u8; 16]>>,
    /// The picture sizes its master playlist offers as (width, height), tallest first (for the Quality list).
    heights: Mutex<Vec<(u32, u32)>>,
    /// Every address handed to the TV, by a short number: the TV's player (like ffmpeg, which cuts at 4 096)
    /// must not be handed an address of 8 KB with the stream's own address inside it.
    table: Mutex<Table>,
}

/// The short numbers of a relayed stream's addresses (the oldest let go: a live stream names new pieces for hours).
#[derive(Default)]
struct Table {
    next: u64,
    by_no: HashMap<u64, (String, Option<Sealed>)>,
    by_key: HashMap<String, u64>,
}

/// How many addresses a stream keeps a number for.
const KEPT: u64 = 20_000;

fn table_key(url: &str, sealed: Option<&Sealed>) -> String {
    format!("{url}\u{1}{}", sealed.map(|k| format!("{}{:?}", k.key, k.iv)).unwrap_or_default())
}

impl Relay {
    /// The loopback address for `url` (its last name kept, so the player sees the kind of file it is).
    fn local(&self, port: u16, id: u64, url: &str, sealed: Option<&Sealed>) -> String {
        let name = url.split(['?', '#']).next().unwrap_or("").rsplit('/').next().filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))).unwrap_or("piece");
        let key = table_key(url, sealed);
        let mut t = self.table.lock().unwrap_or_else(|e| e.into_inner());
        let no = match t.by_key.get(&key) {
            Some(n) => *n,
            None => {
                let n = t.next;
                t.next += 1;
                t.by_no.insert(n, (url.to_string(), sealed.cloned()));
                t.by_key.insert(key, n);
                if n >= KEPT {
                    if let Some((u, k)) = t.by_no.remove(&(n - KEPT)) {
                        t.by_key.remove(&table_key(&u, k.as_ref()));
                    }
                }
                n
            }
        };
        format!("http://127.0.0.1:{port}/h/{id}/{no}/{name}")
    }

    fn lookup(&self, no: u64) -> Option<(String, Option<Sealed>)> {
        self.table.lock().ok()?.by_no.get(&no).cloned()
    }
}

/// How a piece is decrypted: its key's address and its IV.
#[derive(Clone, Debug, PartialEq)]
pub struct Sealed {
    pub key: String,
    pub iv: [u8; 16],
}

pub type Relays = Arc<Mutex<HashMap<u64, Arc<Relay>>>>;

/// A stream being relayed: play `url`; dropping this ends it.
pub struct RelayHandle {
    pub url: String,
    id: u64,
    relays: Relays,
}

impl Drop for RelayHandle {
    fn drop(&mut self) {
        self.relays.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.id);
    }
}

impl RelayHandle {
    /// The picture heights the stream offers (known once its master playlist has been read).
    pub fn heights(&self) -> Vec<(u32, u32)> {
        let r = self.relays.lock().unwrap_or_else(|e| e.into_inner()).get(&self.id).cloned();
        r.and_then(|r| r.heights.lock().ok().map(|h| h.clone())).unwrap_or_default()
    }
}

/// A master playlist's heights, and the playlist keeping only the variants of `cap` (0 or no such variant: all).
pub fn pin_variants(text: &str, cap: u32) -> (Vec<(u32, u32)>, String) {
    let size = |l: &str| attr(l, "RESOLUTION").and_then(|r| {
        let (w, h) = r.split_once('x')?;
        Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))
    });
    let height = |l: &str| size(l).map(|s| s.1);
    let mut heights: Vec<(u32, u32)> = text.lines().filter(|l| l.starts_with("#EXT-X-STREAM-INF")).filter_map(size).collect();
    heights.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(b.0.cmp(&a.0)));
    heights.dedup_by_key(|s| s.1);
    if cap == 0 || !heights.iter().any(|s| s.1 == cap) {
        return (heights, text.to_string());
    }
    let mut out = String::with_capacity(text.len());
    let mut skip = false;
    for line in text.lines() {
        if line.starts_with("#EXT-X-STREAM-INF") {
            skip = height(line) != Some(cap);
        } else if !line.starts_with('#') && !line.trim().is_empty() && skip {
            skip = false;
            continue;
        }
        if !skip || !line.starts_with("#EXT-X-STREAM-INF") {
            out.push_str(line);
            out.push('\n');
        }
    }
    (heights, out)
}

/// `METHOD=AES-128,URI="k",IV=0x…` → its parts.
pub fn attr(tag: &str, name: &str) -> Option<String> {
    let at = tag.find(&format!("{name}="))? + name.len() + 1;
    let rest = &tag[at..];
    Some(if let Some(q) = rest.strip_prefix('"') { q[..q.find('"').unwrap_or(q.len())].to_string() } else { rest[..rest.find(',').unwrap_or(rest.len())].to_string() })
}

pub fn iv_of(text: &str) -> Option<[u8; 16]> {
    let h = text.trim().trim_start_matches("0x").trim_start_matches("0X");
    if h.len() > 32 || h.is_empty() || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let h = format!("{h:0>32}");
    let mut out = [0u8; 16];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&h[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// What one address in a playlist is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// Another playlist (a variant, an audio or subtitle rendition): always read here.
    List,
    /// A piece of media or an init piece.
    Piece,
}

/// A playlist written over for the TV. `to(address, kind, sealed)` gives each address its new form.
/// AES-128 key lines are taken out: the pieces they cover reach the TV decrypted (`sealed` says how).
pub fn rewrite_hls(text: &str, base: &str, to: impl Fn(&str, Kind, Option<&Sealed>) -> String) -> String {
    let master = text.contains("#EXT-X-STREAM-INF");
    let mut out = String::with_capacity(text.len() * 2);
    let (mut key, mut seq): (Option<(String, Option<[u8; 16]>)>, u64) = (None, 0);
    let sealed_for = |key: &Option<(String, Option<[u8; 16]>)>, seq: u64| key.as_ref().map(|(k, iv)| Sealed { key: k.clone(), iv: iv.unwrap_or_else(|| (seq as u128).to_be_bytes()) });
    for line in text.lines() {
        let l = line.trim();
        if let Some(tag) = l.strip_prefix("#EXT-X-KEY:") {
            match attr(tag, "METHOD").as_deref() {
                Some("AES-128") => {
                    key = attr(tag, "URI").map(|u| (join(base, &u), attr(tag, "IV").and_then(|v| iv_of(&v))));
                    continue;
                }
                Some("NONE") => {
                    key = None;
                    continue;
                }
                _ => {}
            }
        }
        if let Some(n) = l.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            seq = n.trim().parse().unwrap_or(0);
        }
        if l.is_empty() {
            out.push_str(line);
        } else if !l.starts_with('#') {
            let kind = if master { Kind::List } else { Kind::Piece };
            out.push_str(&to(&join(base, l), kind, sealed_for(&key, seq).as_ref().filter(|_| kind == Kind::Piece)));
            if kind == Kind::Piece {
                seq += 1;
            }
        } else if let Some(at) = l.find("URI=\"") {
            let rest = &l[at + 5..];
            let end = rest.find('"').unwrap_or(rest.len());
            let (kind, sealed) = if l.starts_with("#EXT-X-MAP") { (Kind::Piece, sealed_for(&key, seq)) } else if l.starts_with("#EXT-X-MEDIA") || l.starts_with("#EXT-X-I-FRAME-STREAM-INF") { (Kind::List, None) } else { (Kind::Piece, None) };
            out.push_str(&format!("{}{}{}", &l[..at + 5], to(&join(base, &rest[..end]), kind, sealed.as_ref()), &rest[end..]));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// AES-128-CBC with PKCS#7 padding, as HLS seals its pieces.
pub fn open_sealed(data: &mut Vec<u8>, key: &[u8; 16], iv: &[u8; 16]) {
    use aes::cipher::{generic_array::GenericArray, BlockDecrypt, KeyInit};
    let cipher = aes::Aes128::new(GenericArray::from_slice(key));
    let mut prev = *iv;
    let whole = data.len() / 16 * 16;
    for chunk in data[..whole].chunks_mut(16) {
        let mut this = [0u8; 16];
        this.copy_from_slice(chunk);
        let block = GenericArray::from_mut_slice(chunk);
        cipher.decrypt_block(block);
        for (b, p) in chunk.iter_mut().zip(prev.iter()) {
            *b ^= p;
        }
        prev = this;
    }
    data.truncate(whole);
    if let Some(&pad) = data.last() {
        if (1..=16).contains(&pad) && data.len() >= pad as usize && data[data.len() - pad as usize..].iter().all(|b| *b == pad) {
            data.truncate(data.len() - pad as usize);
        }
    }
}

/// An address in a playlist, made whole against the playlist's own address.
pub fn join(base: &str, rel: &str) -> String {
    if rel.starts_with("http://") || rel.starts_with("https://") {
        return rel.to_string();
    }
    let origin_end = base.find("://").map(|i| i + 3).and_then(|i| base[i..].find('/').map(|j| i + j)).unwrap_or(base.len());
    if let Some(abs) = rel.strip_prefix("//") {
        return format!("{}//{abs}", &base[..base.find("//").unwrap_or(0)]);
    }
    if rel.starts_with('/') {
        return format!("{}{rel}", &base[..origin_end]);
    }
    let dir = base.split(['?', '#']).next().unwrap_or(base);
    format!("{}/{rel}", &dir[..dir.rfind('/').unwrap_or(dir.len())])
}

/// A playlist with every address it names (pieces, other playlists, keys, init pieces) passed through `to`.
#[cfg(test)]
pub fn rewrite(text: &str, base: &str, to: impl Fn(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() {
            out.push_str(line);
        } else if !l.starts_with('#') {
            out.push_str(&to(&join(base, l)));
        } else if let Some(at) = l.find("URI=\"") {
            let rest = &l[at + 5..];
            let end = rest.find('"').unwrap_or(rest.len());
            out.push_str(&format!("{}{}{}", &l[..at + 5], to(&join(base, &rest[..end])), &rest[end..]));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

pub fn open(relays: &Relays, next: &AtomicU64, port: u16, url: &str, headers: Vec<(String, String)>) -> RelayHandle {
    let id = next.fetch_add(1, Ordering::Relaxed);
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(12))).timeout_recv_response(Some(Duration::from_secs(20))).timeout_recv_body(Some(Duration::from_secs(60))).http_status_as_error(false).user_agent("Nebula").build().into();
    let relay = Arc::new(Relay { agent, headers, keys: Mutex::new(HashMap::new()), heights: Mutex::new(Vec::new()), table: Mutex::new(Table::default()) });
    let first = relay.local(port, id, url, None);
    relays.lock().unwrap_or_else(|e| e.into_inner()).insert(id, relay);
    RelayHandle { url: first, id, relays: relays.clone() }
}

/// Answers `/h/<id>/<number>/<name>`.
pub fn serve(sock: &mut TcpStream, relays: &Relays, port: u16, path: &str, range: Option<&str>) {
    let mut parts = path.trim_start_matches("/h/").splitn(3, '/');
    let id = parts.next().and_then(|v| v.parse::<u64>().ok());
    let no = parts.next().and_then(|v| v.parse::<u64>().ok());
    let relay = id.and_then(|id| relays.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned());
    let found = relay.as_ref().zip(no).and_then(|(r, n)| r.lookup(n));
    let (Some(id), Some((url, sealed)), Some(relay)) = (id, found, relay) else {
        let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };
    let ask = || {
        let mut req = relay.agent.get(&url);
        for (k, v) in &relay.headers {
            req = req.header(k.as_str(), v.as_str());
        }
        if let Some(r) = range.filter(|_| sealed.is_none()) {
            req = req.header("Range", r);
        }
        req.call()
    };
    if let Some(k) = &sealed {
        return serve_sealed(sock, &relay, &url, k, ask);
    }
    let Ok(resp) = crate::images::with_retry(ask) else {
        let _ = sock.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };
    let status = resp.status().as_u16();
    let header = |k: &str| resp.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let (kind, length, span) = (header("content-type"), header("content-length"), header("content-range"));
    let base = resp.get_uri().to_string();
    let mut body = resp.into_body().into_reader();
    // The first bytes tell a playlist whatever its name and type say ("#EXTM3U").
    let mut first = vec![0u8; 16 * 1024];
    let mut got = 0;
    while got < 7 {
        match body.read(&mut first[got..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => got += n,
        }
    }
    first.truncate(got);
    let playlist = kind.to_lowercase().contains("mpegurl") || url.split(['?', '#']).next().unwrap_or("").to_lowercase().ends_with(".m3u8") || first.starts_with(b"#EXTM3U");
    if playlist && status < 300 {
        let mut all = first;
        if body.take(8 << 20).read_to_end(&mut all).is_err() {
            return;
        }
        let mut text = String::from_utf8_lossy(&all).into_owned();
        if text.contains("#EXT-X-STREAM-INF") {
            let (heights, pinned) = pin_variants(&text, crate::dash::cap());
            if let Ok(mut h) = relay.heights.lock() {
                *h = heights;
            }
            text = pinned;
        }
        // Through this app: playlists always, pieces that need headers or decrypting; the rest straight from their server.
        let direct = relay.headers.is_empty();
        let out = rewrite_hls(&text, &base, |abs, kind, sealed| if kind == Kind::Piece && direct && sealed.is_none() { abs.to_string() } else { relay.local(port, id, abs, sealed) });
        let _ = sock.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{out}", out.len()).as_bytes());
        return;
    }
    let reason = match status {
        200 => "OK",
        206 => "Partial Content",
        404 => "Not Found",
        _ => "Status",
    };
    let mut head = format!("HTTP/1.1 {status} {reason}\r\nConnection: close\r\n");
    for (k, v) in [("Content-Type", &kind), ("Content-Length", &length), ("Content-Range", &span)] {
        if !v.is_empty() {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
    }
    head.push_str("\r\n");
    if sock.write_all(head.as_bytes()).is_err() || sock.write_all(&first).is_err() {
        return;
    }
    // Handed on as it arrives.
    let mut buf = vec![0u8; 64 * 1024];
    while let Ok(n) = body.read(&mut buf) {
        if n == 0 || sock.write_all(&buf[..n]).is_err() {
            break;
        }
    }
}

/// A sealed piece: fetched whole, decrypted with its key (fetched once per stream), handed on.
fn serve_sealed(sock: &mut TcpStream, relay: &Relay, url: &str, k: &Sealed, ask: impl FnMut() -> Result<ureq::http::Response<ureq::Body>, ureq::Error>) {
    let fail = |sock: &mut TcpStream| {
        let _ = sock.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    };
    let cached = relay.keys.lock().ok().and_then(|m| m.get(&k.key).copied());
    let key = cached.or_else(|| {
        let ask_key = || {
            let mut req = relay.agent.get(&k.key);
            for (n, v) in &relay.headers {
                req = req.header(n.as_str(), v.as_str());
            }
            req.call()
        };
        let mut resp = crate::images::with_retry(ask_key).ok().filter(|r| r.status().is_success())?;
        let bytes = resp.body_mut().with_config().limit(64).read_to_vec().ok()?;
        let key: [u8; 16] = bytes.get(..16)?.try_into().ok()?;
        if let Ok(mut m) = relay.keys.lock() {
            m.insert(k.key.clone(), key);
        }
        Some(key)
    });
    let Some(key) = key else {
        crate::log("relay: the key of an encrypted HLS stream could not be fetched");
        return fail(sock);
    };
    let Ok(mut resp) = crate::images::with_retry(ask) else { return fail(sock) };
    if !resp.status().is_success() {
        return fail(sock);
    }
    let kind = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("application/octet-stream").to_string();
    let Ok(mut data) = resp.body_mut().with_config().limit(96 << 20).read_to_vec() else { return fail(sock) };
    open_sealed(&mut data, &key, &k.iv);
    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len());
    let _ = sock.write_all(head.as_bytes()).and_then(|_| sock.write_all(&data));
    let _ = url;
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_iv_that_is_not_hex_is_no_iv() {
        assert_eq!(iv_of("0x0000000000000000000000000000000A").map(|v| v[15]), Some(10));
        // A character of two or more bytes must not cut the text in the middle of itself.
        assert_eq!(iv_of("0x\u{e9}\u{e9}\u{e9}\u{e9}"), None);
        assert_eq!(iv_of("\u{20ac}abc"), None);
    }

    use super::*;

    #[test]
    fn every_address_in_a_playlist_comes_back_through_the_app() {
        let text = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\",IV=0x1\n#EXT-X-MAP:URI=\"/init.mp4\"\n#EXTINF:4,\nseg1.ts\nhttps://cdn.example/seg2.ts?t=1\n";
        let out = rewrite(text, "https://a.example/live/x/index.m3u8?tok=9", |abs| format!("<{abs}>"));
        assert_eq!(out, "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"<https://a.example/live/x/key.bin>\",IV=0x1\n#EXT-X-MAP:URI=\"</init.mp4>\"\n#EXTINF:4,\n<https://a.example/live/x/seg1.ts>\n<https://cdn.example/seg2.ts?t=1>\n".replace("</init.mp4>", "<https://a.example/init.mp4>"));
        let r = Relay { agent: ureq::Agent::new_with_defaults(), headers: Vec::new(), keys: Mutex::new(HashMap::new()), heights: Mutex::new(Vec::new()), table: Mutex::new(Table::default()) };
        let at = r.local(9000, 3, "https://a.example/x/seg1.ts?t=1", None);
        assert_eq!(at, "http://127.0.0.1:9000/h/3/0/seg1.ts");
        assert!(r.local(9000, 3, "https://a.example/x/a b.ts", None).ends_with("/1/piece"));
        assert_eq!(r.local(9000, 3, "https://a.example/x/seg1.ts?t=1", None), at, "the same address keeps its number");
        assert_eq!(r.lookup(0).map(|e| e.0).as_deref(), Some("https://a.example/x/seg1.ts?t=1"));
    }

    #[test]
    fn an_aes_128_playlist_loses_its_key_lines_and_its_pieces_come_back_decrypted() {
        let text = "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:7\n#EXT-X-KEY:METHOD=AES-128,URI=\"k.bin\"\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:2,\ns7.m4s\n#EXTINF:2,\ns8.m4s\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:2,\ns9.m4s\n";
        let out = rewrite_hls(text, "https://a.example/v/index.m3u8", |abs, kind, sealed| format!("<{abs}|{kind:?}|{}>", sealed.map_or("clear".to_string(), |k| format!("{}@{}", k.key, k.iv[15]))));
        assert!(!out.contains("EXT-X-KEY"), "{out}");
        assert!(out.contains("URI=\"<https://a.example/v/init.mp4|Piece|https://a.example/v/k.bin@7>\""), "{out}");
        assert!(out.contains("<https://a.example/v/s7.m4s|Piece|https://a.example/v/k.bin@7>"));
        assert!(out.contains("<https://a.example/v/s8.m4s|Piece|https://a.example/v/k.bin@8>"));
        assert!(out.contains("<https://a.example/v/s9.m4s|Piece|clear>"));
        // A master playlist's variants and renditions are playlists, read here too.
        let master = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",URI=\"a.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=1\nv.m3u8\n";
        let out = rewrite_hls(master, "https://a.example/m.m3u8", |abs, kind, _| format!("<{abs}|{kind:?}>"));
        assert!(out.contains("<https://a.example/a.m3u8|List>") && out.contains("<https://a.example/v.m3u8|List>"), "{out}");
        // A sealed piece's number brings back its key's address and IV.
        let k = Sealed { key: "https://a.example/v/k.bin".into(), iv: (7u128).to_be_bytes() };
        let r = Relay { agent: ureq::Agent::new_with_defaults(), headers: Vec::new(), keys: Mutex::new(HashMap::new()), heights: Mutex::new(Vec::new()), table: Mutex::new(Table::default()) };
        let at = r.local(9000, 3, "https://a.example/v/s7.m4s", Some(&k));
        assert!(at.len() < 60, "{at}");
        assert_eq!(r.lookup(0), Some(("https://a.example/v/s7.m4s".to_string(), Some(k))));
        // AES-128-CBC with PKCS#7, against openssl.
        let hexb = |h: &str| (0..h.len() / 2).map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap()).collect::<Vec<u8>>();
        let mut data = hexb("8690eadee3b8157a28044c7e0525f2a915be21676eac82cf095abde0e955f885b4d0b2a610e4d01513664f68adfb94f6");
        let key: [u8; 16] = hexb("000102030405060708090a0b0c0d0e0f").try_into().unwrap();
        open_sealed(&mut data, &key, &(7u128).to_be_bytes());
        assert_eq!(String::from_utf8(data).unwrap(), "a piece of an HLS stream, 37 bytes!!");
    }

    #[test]
    fn a_chosen_quality_keeps_only_its_variants() {
        let m = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=9,RESOLUTION=1920x1080\na.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=4,RESOLUTION=1280x720\nb.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=2,RESOLUTION=960x540\nc.m3u8\n";
        let (h, out) = pin_variants(m, 720);
        assert_eq!(h, vec![(1920, 1080), (1280, 720), (960, 540)]);
        assert!(out.contains("b.m3u8") && !out.contains("a.m3u8") && !out.contains("c.m3u8"), "{out}");
        assert_eq!(pin_variants(m, 0).1, m);
        assert_eq!(pin_variants(m, 480).1, m);
    }
}
