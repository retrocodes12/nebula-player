//! The little HTTP the television speaks to the engine: its request, and the stretch it asks for.
use std::io::Read;
use std::net::TcpStream;
use std::time::Duration;

/// "bytes=a-b", "bytes=a-", "bytes=-n" within a stream of `len` bytes: the first and last byte asked for.
pub fn range_of(header: Option<&str>, len: u64) -> Option<(u64, u64)> {
    let Some(spec) = header.and_then(|h| h.trim().strip_prefix("bytes=")) else { return (len > 0).then(|| (0, len - 1)) };
    let (a, b) = spec.split(',').next()?.trim().split_once('-')?;
    let (from, to) = match (a.trim().parse::<u64>().ok(), b.trim().parse::<u64>().ok()) {
        (Some(from), Some(to)) => (from, to.min(len.saturating_sub(1))),
        (Some(from), None) => (from, len.saturating_sub(1)),
        (None, Some(last)) => (len.saturating_sub(last), len.saturating_sub(1)),
        (None, None) => return None,
    };
    (from <= to && from < len).then_some((from, to))
}

/// The request line and headers of what a player sent: (method, path, Range).
pub fn request(sock: &mut TcpStream) -> Option<(String, String, Option<String>)> {
    let _ = sock.set_read_timeout(Some(Duration::from_secs(10)));
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && head.len() < 16 * 1024 {
        if sock.read(&mut byte).ok()? == 0 {
            return None;
        }
        head.push(byte[0]);
    }
    let text = String::from_utf8_lossy(&head);
    let mut lines = text.lines();
    let mut first = lines.next()?.split_whitespace();
    let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
    let range = lines.filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case("range")).map(|(_, v)| v.trim().to_string());
    Some((method, path, range))
}
