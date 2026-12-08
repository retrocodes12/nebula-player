//! A small WebSocket client (RFC 6455) for the watch party's relay: text
//! messages each way over `ws://` or `wss://`, pings answered, nothing else.
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

trait Wire: Read + Write + Send {}
impl<T: Read + Write + Send> Wire for T {}

fn b64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// A frame: FIN set, the opcode, the payload masked as a client must.
pub fn frame(op: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut f = vec![0x80 | op];
    match payload.len() {
        n if n < 126 => f.push(0x80 | n as u8),
        n if n < 65536 => {
            f.push(0x80 | 126);
            f.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            f.push(0x80 | 127);
            f.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    f.extend_from_slice(&mask);
    f.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    f
}

/// Takes one whole frame off the front of `buf`: (opcode, payload), or None while it is not all there yet.
pub fn take_frame(buf: &mut Vec<u8>) -> Option<(u8, Vec<u8>)> {
    if buf.len() < 2 {
        return None;
    }
    let op = buf[0] & 0x0F;
    let (mut len, mut at) = ((buf[1] & 0x7F) as usize, 2usize);
    if len == 126 {
        len = u16::from_be_bytes([*buf.get(2)?, *buf.get(3)?]) as usize;
        at = 4;
    } else if len == 127 {
        len = u64::from_be_bytes(buf.get(2..10)?.try_into().ok()?) as usize;
        at = 10;
    }
    let mask = if buf[1] & 0x80 != 0 {
        let m: [u8; 4] = buf.get(at..at + 4)?.try_into().ok()?;
        at += 4;
        Some(m)
    } else {
        None
    };
    let mut p = buf.get(at..at + len)?.to_vec();
    if let Some(m) = mask {
        p.iter_mut().enumerate().for_each(|(i, b)| *b ^= m[i % 4]);
    }
    buf.drain(..at + len);
    Some((op, p))
}

fn random4() -> [u8; 4] {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(7) as u64;
    let x = n.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (std::process::id() as u64).rotate_left(17);
    (x as u32).to_be_bytes()
}

/// After the handshake reads wait only a moment, so messages to send are not held back.
fn set_wait(_wire: &mut dyn Wire, _url: &str) {}

fn open(url: &str) -> Result<Box<dyn Wire>, String> {
    let (tls, rest) = if let Some(r) = url.strip_prefix("wss://") { (true, r) } else if let Some(r) = url.strip_prefix("ws://") { (false, r) } else { return Err("not a WebSocket address".into()) };
    let (hostport, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let path = if path.is_empty() { "/" } else { path };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if p.parse::<u16>().is_ok() => (h.to_string(), p.parse::<u16>().unwrap_or(443)),
        _ => (hostport.to_string(), if tls { 443 } else { 80 }),
    };
    let tcp = TcpStream::connect((host.as_str(), port)).map_err(|e| format!("connect: {e}"))?;
    let later = tcp.try_clone().map_err(|e| e.to_string())?;
    tcp.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let mut wire: Box<dyn Wire> = if tls {
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_safe_default_protocol_versions().map_err(|e| e.to_string())?.with_root_certificates(roots).with_no_client_auth();
        let name = rustls::pki_types::ServerName::try_from(host.clone()).map_err(|e| e.to_string())?;
        let conn = rustls::ClientConnection::new(Arc::new(config), name).map_err(|e| e.to_string())?;
        Box::new(rustls::StreamOwned::new(conn, tcp))
    } else {
        Box::new(tcp)
    };
    let key = b64(&[random4(), random4(), random4(), random4()].concat());
    let ask = format!("GET {path} HTTP/1.1\r\nHost: {hostport}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nUser-Agent: Nebula\r\n\r\n");
    wire.write_all(ask.as_bytes()).map_err(|e| e.to_string())?;
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && head.len() < 8192 {
        wire.read_exact(&mut b).map_err(|e| e.to_string())?;
        head.push(b[0]);
    }
    if !head.starts_with(b"HTTP/1.1 101") {
        return Err(format!("the relay answered {}", String::from_utf8_lossy(&head).lines().next().unwrap_or("")));
    }
    // From here a read waits only a moment (the same socket under the TLS layer). Windows (a development build only)
    // leaves a socket whose read timed out in an undefined state, so there it does not wait at all and the pump sleeps.
    #[cfg(not(windows))]
    later.set_read_timeout(Some(Duration::from_millis(120))).ok();
    #[cfg(windows)]
    later.set_nonblocking(true).ok();
    Ok(wire)
}

/// A connection: messages to send go on `out`, messages that arrive come on `inbox` (a None means it closed).
pub struct Socket {
    pub out: Sender<String>,
    pub inbox: Receiver<Option<String>>,
}

pub fn connect(url: &str) -> Socket {
    let (out, outgoing) = channel::<String>();
    let (tx, inbox) = channel();
    let url = url.to_string();
    std::thread::spawn(move || {
        let mut wire = match open(&url) {
            Ok(w) => w,
            Err(why) => {
                crate::log(&format!("party: the relay could not be reached ({why})"));
                let _ = tx.send(None);
                return;
            }
        };
        // One thread for both ways: a short wait for bytes, then whatever waits to be sent.
        let _ = wire.flush();
        set_wait(&mut *wire, &url);
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = vec![0u8; 16 * 1024];
        loop {
            loop {
                match outgoing.try_recv() {
                    Ok(text) => {
                        if wire.write_all(&frame(1, text.as_bytes(), random4())).and_then(|_| wire.flush()).is_err() {
                            let _ = tx.send(None);
                            return;
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        let _ = wire.write_all(&frame(8, &[3, 232], random4()));
                        return;
                    }
                }
            }
            match wire.read(&mut chunk) {
                Ok(0) => {
                    let _ = tx.send(None);
                    return;
                }
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    #[cfg(windows)]
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => {
                    let _ = tx.send(None);
                    return;
                }
            }
            if buf.len() > 2 << 20 {
                let _ = tx.send(None);
                return;
            }
            while let Some((op, p)) = take_frame(&mut buf) {
                match op {
                    1 => {
                        let _ = tx.send(Some(String::from_utf8_lossy(&p).into_owned()));
                    }
                    9 => {
                        let _ = wire.write_all(&frame(10, &p, random4()));
                    }
                    8 => {
                        let _ = tx.send(None);
                        return;
                    }
                    _ => {}
                }
            }
        }
    });
    Socket { out, inbox }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_masked_and_sized_as_the_standard_says() {
        let f = frame(1, b"Hi", [1, 2, 3, 4]);
        assert_eq!(f, [0x81, 0x82, 1, 2, 3, 4, b'H' ^ 1, b'i' ^ 2]);
        assert_eq!(&frame(1, &[0; 300], [0; 4])[..4], &[0x81, 0xFE, 1, 44]);
        assert_eq!(b64(b"Ma"), "TWE=");
        assert_eq!(b64(b"Man"), "TWFu");
        // A frame arriving in two parts is taken once whole.
        let mut buf = vec![0x81, 0x03, b'a'];
        assert_eq!(take_frame(&mut buf), None);
        buf.extend_from_slice(b"bc\x81");
        assert_eq!(take_frame(&mut buf), Some((1, b"abc".to_vec())));
        assert_eq!(buf, [0x81]);
    }
}
