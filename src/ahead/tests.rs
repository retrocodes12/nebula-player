//! The engine against a stream server made for the test: what comes out must be
//! the stream byte for byte, held ahead, and passed on untouched when it cannot be held.
use super::*;
use std::io::Read;
use std::sync::atomic::AtomicUsize;

fn byte(i: u64) -> u8 {
    ((i * 7 + i / 251) % 256) as u8
}

/// A stream server on the loopback: `/file` hands out stretches of a `len`-byte pattern, `/r` redirects
/// to it, `/whole` answers without stretches. Returns its address and a count of the requests it got.
fn origin(len: u64) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    std::thread::spawn(move || {
        for mut sock in listener.incoming().flatten() {
            let counted = counted.clone();
            std::thread::spawn(move || {
                let Some((_, path, range)) = request(&mut sock) else { return };
                let n = counted.fetch_add(1, Ordering::Relaxed) + 1;
                // `/flaky`: the first connection drops unanswered, every second one is cut halfway through its body.
                if path.starts_with("/flaky") && n == 1 {
                    return;
                }
                // `/gone`: a link that runs out after the first look.
                if path.starts_with("/gone") && n > 1 {
                    let _ = sock.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    return;
                }
                if path.starts_with("/r") {
                    let _ = sock.write_all(b"HTTP/1.1 302 Found\r\nLocation: /file\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    return;
                }
                if path.starts_with("/whole") {
                    let _ = sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: 4\r\nConnection: close\r\n\r\nabcd");
                    return;
                }
                let Some((from, to)) = range_of(range.as_deref(), len) else { return };
                let head = format!("HTTP/1.1 206 Partial Content\r\nContent-Type: video/x-matroska\r\nContent-Range: bytes {from}-{to}/{len}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", to - from + 1);
                let body: Vec<u8> = (from..=to).map(byte).collect();
                let _ = sock.write_all(head.as_bytes());
                let cut = if path.starts_with("/flaky") && n % 2 == 0 { body.len() / 2 } else { body.len() };
                let _ = sock.write_all(&body[..cut]);
            });
        }
    });
    (base, hits)
}

/// Asks the engine for a stretch the way a player does: the status line and up to `want` bytes of the body.
fn get(url: &str, range: Option<&str>, want: usize) -> (String, Vec<u8>, TcpStream) {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    let mut sock = TcpStream::connect(host).unwrap();
    let range = range.map(|r| format!("Range: {r}\r\n")).unwrap_or_default();
    sock.write_all(format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\n{range}\r\n").as_bytes()).unwrap();
    let mut head = Vec::new();
    let mut one = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        assert_eq!(sock.read(&mut one).unwrap(), 1, "the engine closed before answering");
        head.push(one[0]);
    }
    let mut body = vec![0u8; want];
    let mut got = 0;
    while got < want {
        match sock.read(&mut body[got..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => got += n,
        }
    }
    body.truncate(got);
    (String::from_utf8_lossy(&head).into_owned(), body, sock)
}

#[test]
fn a_stretch_comes_back_byte_for_byte_through_a_redirect() {
    let len = 6 * BLOCK + 12_345;
    let (base, _) = origin(len);
    let engine = Engine::start().unwrap();
    let held = engine.open(&format!("{base}/r/film.mkv"), Vec::new(), 64 << 20).unwrap();
    assert!(held.url.ends_with("/stream.mkv"));
    // Across a block boundary, in the middle.
    let (head, body, _) = get(&held.url, Some("bytes=1048000-1049999"), 2000);
    assert!(head.starts_with("HTTP/1.1 206"), "{head}");
    assert!(head.contains(&format!("Content-Range: bytes 1048000-1049999/{len}")) && head.contains("video/x-matroska"));
    assert_eq!(body, (1_048_000..1_050_000).map(byte).collect::<Vec<u8>>());
    // From near the end to the end, as a player looking for an index does.
    let from = len - 70_000;
    let (head, body, _) = get(&held.url, Some(&format!("bytes={from}-")), 80_000);
    assert!(head.contains(&format!("Content-Length: {}", 70_000)));
    assert_eq!(body, (from..len).map(byte).collect::<Vec<u8>>());
    // The whole thing without a stretch named.
    let (head, body, _) = get(&held.url, None, 3000);
    assert!(head.starts_with("HTTP/1.1 200"));
    assert_eq!(body, (0..3000).map(byte).collect::<Vec<u8>>());
    let (head, _, _) = get(&held.url, Some(&format!("bytes={len}-")), 0);
    assert!(head.starts_with("HTTP/1.1 416"));
}

#[test]
fn it_reads_ahead_of_a_player_that_reads_slowly() {
    let len = 40 * BLOCK;
    let (base, hits) = origin(len);
    let engine = Engine::start().unwrap();
    let held = engine.open(&format!("{base}/file"), Vec::new(), 20 << 20).unwrap();
    // A player takes a little from the fifth megabyte and then sits there.
    let (_, body, _keep) = get(&held.url, Some(&format!("bytes={}-", 5 * BLOCK)), 1000);
    assert_eq!(body.len(), 1000);
    let waited = Instant::now();
    let stats = loop {
        let s = held.stats().unwrap();
        if s.ahead >= 10 * BLOCK || waited.elapsed() > Duration::from_secs(10) {
            break s;
        }
        std::thread::sleep(Duration::from_millis(30));
    };
    // Twenty megabytes may be held, eight of them behind the playhead: twelve lie ahead, and no more are fetched.
    assert!(stats.ahead >= 10 * BLOCK, "only {} bytes ahead", stats.ahead);
    assert_eq!(stats.len, len);
    std::thread::sleep(Duration::from_millis(300));
    assert!(held.stats().unwrap().held <= 26 * BLOCK, "held {}", held.stats().unwrap().held);
    // A handful of requests did it, not one per megabyte.
    assert!(hits.load(Ordering::Relaxed) < 14, "{} requests", hits.load(Ordering::Relaxed));
    drop(held);
    let (head, _, _) = get(&format!("http://127.0.0.1:{}/s/1/stream", engine.port), None, 0);
    assert!(head.starts_with("HTTP/1.1 404"));
}

#[test]
fn what_cannot_be_held_is_passed_on() {
    let (base, _) = origin(BLOCK);
    let engine = Engine::start().unwrap();
    assert!(engine.open(&format!("{base}/live/index.m3u8?token=1"), Vec::new(), 64 << 20).is_none());
    assert!(engine.open("magnet:?xt=urn:btih:abc", Vec::new(), 64 << 20).is_none());
    // A server that hands out no stretches: the player is sent to it.
    let held = engine.open(&format!("{base}/whole"), Vec::new(), 64 << 20).unwrap();
    let (head, _, _) = get(&held.url, Some("bytes=0-"), 0);
    assert!(head.starts_with("HTTP/1.1 302") && head.contains(&format!("Location: {base}/whole")), "{head}");
}

#[test]
fn stretches_are_read_as_players_write_them() {
    assert_eq!(range_of(Some("bytes=10-19"), 100), Some((10, 19)));
    assert_eq!(range_of(Some("bytes=10-"), 100), Some((10, 99)));
    assert_eq!(range_of(Some("bytes=-30"), 100), Some((70, 99)));
    assert_eq!(range_of(Some("bytes=90-500"), 100), Some((90, 99)));
    assert_eq!(range_of(None, 100), Some((0, 99)));
    assert_eq!(range_of(Some("bytes=100-"), 100), None);
    assert_eq!(range_of(Some("items=1-2"), 100), Some((0, 99)));
}

#[test]
fn a_connection_that_drops_at_the_start_or_halfway_does_not_break_the_stream() {
    let len = 5 * BLOCK + 777;
    let (base, hits) = origin(len);
    let engine = Engine::start().unwrap();
    let held = engine.open(&format!("{base}/flaky/film.mkv"), Vec::new(), 64 << 20).unwrap();
    // The player asks for three megabytes across the middle: every byte comes, in order, whatever the server did.
    let from = BLOCK / 2;
    let (head, body, _) = get(&held.url, Some(&format!("bytes={from}-{}", from + 3 * BLOCK - 1)), 3 * BLOCK as usize);
    assert!(head.starts_with("HTTP/1.1 206"), "{head}");
    assert_eq!(body.len(), 3 * BLOCK as usize);
    assert!(body == (from..from + 3 * BLOCK).map(byte).collect::<Vec<u8>>(), "the bytes differ");
    assert!(hits.load(Ordering::Relaxed) > 3, "the server was not asked again");
    assert!(!held.stats().unwrap().dead);
}

#[test]
fn a_link_that_runs_out_is_reported_dead() {
    let (base, _) = origin(4 * BLOCK);
    let engine = Engine::start().unwrap();
    let held = engine.open(&format!("{base}/gone/film.mkv"), Vec::new(), 64 << 20).unwrap();
    let waited = Instant::now();
    while !held.stats().is_some_and(|s| s.dead) {
        assert!(waited.elapsed() < DEAD_AFTER + Duration::from_secs(10), "never reported dead");
        std::thread::sleep(Duration::from_millis(100));
    }
}
