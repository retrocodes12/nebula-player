//! The og's badge pictures on a release card (its "fusion" pack, the white copies
//! in `badges/w/`): the first picture mark (Dolby Vision, HDR10+, HDR…) and the
//! first sound mark (Atmos, TrueHD, Dolby Digital Plus, DTS…) a row's text names.
//! Each is made into a texture once and drawn at the card's height.
use crate::render::{Renderer, WHITE};
use std::cell::RefCell;
use std::collections::HashMap;

const FILES: &[(&str, &[u8])] = &[
    ("dolby_vision", include_bytes!("../assets/badges/dolby_vision.png")),
    ("hdr10_plus", include_bytes!("../assets/badges/hdr10_plus.png")),
    ("hdr10", include_bytes!("../assets/badges/hdr10.png")),
    ("hdr", include_bytes!("../assets/badges/hdr.png")),
    ("sdr", include_bytes!("../assets/badges/SDR_transparent_4x.png")),
    ("imax_enhanced", include_bytes!("../assets/badges/imax_enhanced.png")),
    ("imax", include_bytes!("../assets/badges/imax.png")),
    ("dolby_atmos", include_bytes!("../assets/badges/dolby_atmos.png")),
    ("truehd", include_bytes!("../assets/badges/truehd.png")),
    ("dolby_digital_plus", include_bytes!("../assets/badges/dolby_digital_plus.png")),
    ("dolby_digital", include_bytes!("../assets/badges/dolby_digital.png")),
    ("dts_x", include_bytes!("../assets/badges/dts_x.png")),
    ("dts_hd_master_audio", include_bytes!("../assets/badges/dts_hd_master_audio.png")),
    ("dts_hd", include_bytes!("../assets/badges/dts_hd.png")),
    ("dts", include_bytes!("../assets/badges/dts.png")),
];

/// The badges a row's text earns, in the og's order: its first picture mark, then its first sound mark.
/// `lower` is the text in lower case, `tokens` its words.
pub fn of(lower: &str, tokens: &[String]) -> Vec<&'static str> {
    let has = |any: &[&str]| tokens.iter().any(|t| any.contains(&t.as_str()));
    let near = |a: &str, b: &str| lower.contains(&format!("{a} {b}")) || lower.contains(&format!("{a}.{b}")) || lower.contains(&format!("{a}-{b}")) || lower.contains(&format!("{a}_{b}")) || lower.contains(&format!("{a}{b}"));
    let picture = if has(&["dv", "dovi"]) || near("dolby", "vision") {
        Some("dolby_vision")
    } else if has(&["hdr10+", "hdr10plus"]) || lower.contains("hdr 10+") {
        Some("hdr10_plus")
    } else if has(&["hdr10"]) || near("hdr", "10") {
        Some("hdr10")
    } else if has(&["hdr"]) {
        Some("hdr")
    } else if has(&["sdr"]) {
        Some("sdr")
    } else if near("imax", "enhanced") {
        Some("imax_enhanced")
    } else if has(&["imax"]) {
        Some("imax")
    } else {
        None
    };
    let dts_hd = near("dts", "hd") || has(&["dtshd"]);
    let sound = if has(&["atmos"]) {
        Some("dolby_atmos")
    } else if has(&["truehd"]) || near("true", "hd") {
        Some("truehd")
    } else if has(&["ddp", "dd+", "eac3"]) || tokens.iter().any(|t| t.starts_with("ddp") && t[3..].bytes().all(|b| b.is_ascii_digit())) || near("digital", "plus") || lower.contains("e-ac-3") || lower.contains("e-ac3") {
        Some("dolby_digital_plus")
    } else if has(&["dd", "ac3"]) || tokens.iter().any(|t| t.starts_with("dd") && t.len() > 2 && t[2..].bytes().all(|b| b.is_ascii_digit())) || near("dolby", "digital") || lower.contains("ac-3") {
        Some("dolby_digital")
    } else if tokens.windows(2).any(|w| w[0] == "dts" && w[1] == "x") || has(&["dtsx"]) || lower.contains("dts:x") {
        Some("dts_x")
    } else if dts_hd && (lower.contains("hd ma") || lower.contains("hd.ma") || lower.contains("hd-ma") || lower.contains("hdma") || lower.contains("master")) {
        Some("dts_hd_master_audio")
    } else if dts_hd {
        Some("dts_hd")
    } else if has(&["dts"]) {
        Some("dts")
    } else {
        None
    };
    picture.into_iter().chain(sound).collect()
}

thread_local! {
    static MADE: RefCell<HashMap<&'static str, (u32, f32)>> = RefCell::new(HashMap::new());
}

/// Draws badge `name` `h` screen pixels tall with its top left at (x, y). Returns its width (screen pixels).
pub fn draw(r: &mut Renderer, name: &str, x: f32, y: f32, h: f32) -> f32 {
    let Some((key, bytes)) = FILES.iter().find(|(n, _)| *n == name) else { return 0.0 };
    let made = MADE.with(|m| {
        *m.borrow_mut().entry(*key).or_insert_with(|| match image::load_from_memory(bytes) {
            Ok(img) => {
                let img = img.to_rgba8();
                let (w, hh) = img.dimensions();
                (r.texture(w as i32, hh as i32, crate::gl::RGBA, Some(img.as_raw())), w as f32 / hh.max(1) as f32)
            }
            Err(_) => (0, 0.0),
        })
    });
    let (tex, k) = made;
    if tex == 0 {
        return 0.0;
    }
    let w = (h * k).round();
    r.image(tex, x.round(), y.round(), w, h.round(), 0.0, [0.0, 0.0, 1.0, 1.0], WHITE);
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(s: &str) -> Vec<String> {
        s.split(|c: char| !c.is_ascii_alphanumeric() && c != '+').filter(|t| !t.is_empty()).map(str::to_string).collect()
    }

    #[test]
    fn the_first_picture_mark_and_the_first_sound_mark() {
        let t = "nebula.promo.uhd.bluray.2160p.truehd.7.1.atmos.dv.hevc.remux-nebula.mkv";
        assert_eq!(of(t, &tokens(t)), ["dolby_vision", "dolby_atmos"]);
        let t = "nebula.promo.1080p.amzn.web-dl.ddp5.1.h.264-nebula.mp4";
        assert_eq!(of(t, &tokens(t)), ["dolby_digital_plus"]);
        let t = "film.2019.1080p.bluray.dts-hd.ma.5.1.x264";
        assert_eq!(of(t, &tokens(t)), ["dts_hd_master_audio"]);
        let t = "film.2160p.hdr10.dts.x264";
        assert_eq!(of(t, &tokens(t)), ["hdr10", "dts"]);
    }
}
