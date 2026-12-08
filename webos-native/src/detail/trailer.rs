//! A title's trailer. Catalogs name a trailer by a video id only (`trailerStreams`
//! [{ytId}] or `trailers` [{source, type}]), never a file. The web player plays
//! it in a page that holds the video site's player; this app has no browser, so
//! the TV's own YouTube app is asked to open it, with a code for a phone beside.
use crate::render::{Renderer, WHITE};
use crate::signin::{draw_qr, qr_modules};
use crate::text::{Text, REGULAR, SEMIBOLD};
use crate::ui::{px, INK_DIM, INK_FAINT};
use serde_json::{json, Value};

/// The trailer's video id, the way the web player chooses it.
pub fn of(meta: &Value) -> Option<String> {
    let ok = |v: &Value| v.as_str().filter(|s| (6..=20).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')).map(str::to_string);
    let streams = meta["trailerStreams"].as_array().into_iter().flatten().find_map(|t| ok(&t["ytId"]));
    let list = meta["trailers"].as_array();
    streams
        .or_else(|| list.into_iter().flatten().filter(|t| t["type"].as_str().is_some_and(|k| k.to_lowercase().contains("trailer"))).find_map(|t| ok(&t["source"])))
        .or_else(|| list.into_iter().flatten().find_map(|t| ok(&t["source"])))
}

pub struct Shown {
    pub qr: Option<(usize, Vec<bool>)>,
    pub opened: bool,
}

/// Asks the TV to open its YouTube app on the video (true when the request could be sent at all).
pub fn open(id: &str) -> bool {
    let Ok(bus) = crate::luna::Bus::open(&format!("com.nebula.player.native.trailer{}", std::process::id())) else { return false };
    let (tx, rx) = std::sync::mpsc::channel();
    let body = json!({ "id": "youtube.leanback.v4", "params": { "contentTarget": format!("v={id}") } });
    bus.call("luna://com.webos.applicationManager/launch", &body.to_string(), &tx, false);
    let answer = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap_or_default();
    crate::log(&format!("trailer: the YouTube app was asked -> {}", answer.chars().take(120).collect::<String>()));
    answer.contains("\"returnValue\":true")
}

pub fn show(id: &str) -> Shown {
    let opened = std::env::var_os("NEBULA_FAKE_PLAYER").is_none() && open(id);
    Shown { qr: qr_modules(&format!("https://www.youtube.com/watch?v={id}")), opened }
}

pub fn draw(r: &mut Renderer, t: &mut Text, s: f32, sh: &Shown) {
    r.fill(0.0, 0.0, 1920.0 * s, 1080.0 * s, [0, 0, 0, 230]);
    r.rrect(360.0 * s, 250.0 * s, 1200.0 * s, 580.0 * s, crate::theme::R_PANEL * s, [24, 24, 28, 255]);
    if let Some(qr) = &sh.qr {
        draw_qr(r, s, qr, 420.0, 310.0, 460.0);
    }
    let x = 940.0;
    t.draw(r, crate::text::MONO, px(crate::theme::FACTS, s), x * s, 336.0 * s, "TRAILER", crate::theme::accent());
    t.draw(r, SEMIBOLD, px(crate::theme::HEAD, s), x * s, 384.0 * s, "Watch it on your phone", WHITE);
    let words = if sh.opened { "Opening the video app on this TV. Or point your phone\u{2019}s camera at the code." } else { "Point your phone\u{2019}s camera at the code to watch it there." };
    for (i, line) in t.wrap(REGULAR, px(crate::theme::BODY, s), words, 560.0 * s, 4).iter().enumerate() {
        t.draw(r, REGULAR, px(crate::theme::BODY, s), x * s, (434.0 + i as f32 * 35.0) * s, line, INK_DIM);
    }
    t.draw(r, crate::text::MONO, px(crate::theme::FACTS, s), x * s, 760.0 * s, "BACK: CLOSE", INK_FAINT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trailer_is_chosen_as_the_web_player_chooses_it() {
        assert_eq!(of(&json!({ "trailerStreams": [{ "ytId": "bad id!" }, { "ytId": "zSWdZVtXT7E" }] })).as_deref(), Some("zSWdZVtXT7E"));
        assert_eq!(of(&json!({ "trailers": [{ "source": "aaaaaaaaaaa", "type": "Clip" }, { "source": "bbbbbbbbbbb", "type": "Trailer" }] })).as_deref(), Some("bbbbbbbbbbb"));
        assert_eq!(of(&json!({ "trailers": [{ "source": "ccccccccccc", "type": "Clip" }] })).as_deref(), Some("ccccccccccc"));
        assert_eq!(of(&json!({})), None);
    }
}
