//! Nebula's look on the television, taken from the web player's own TV sheet (the og app,
//! `html.tv` in webos-player/index.html): its colours (`--label`, `--label2`, `--sep`, `--l1`…),
//! Geist with the og's letter-spacing, the og's pill buttons and chips, and its focus marks:
//! - a button that is the page's main action is a white pill; the others are outlined ("ghost");
//! - FOCUS on a white pill is a white ring outside a black gap, on anything else a white ring
//!   (a card also grows a little, `--fzoom`);
//! - a chip in force (a filter, a season) is filled white with black words.
//!
//! Measures are 1080p units; a CSS box's text baseline is its top + 1.005 × the size (Geist's
//! ascent, line-height normal = 1.3 × the size).
use crate::render::{Color, Renderer, BLACK, WHITE};
use crate::text::{Text, BOLD, MEDIUM, MONO, REGULAR, SEMIBOLD};
use crate::ui::px;
use std::cell::Cell;

/// Text sizes, 1080p units (the og's TV sizes).
pub const DISPLAY: f32 = 62.0;
/// A page's title (`.page-title`: 52 px, 700).
pub const TITLE: f32 = 52.0;
pub const HEAD: f32 = 26.0;
pub const BODY: f32 = 20.0;
pub const SMALL: f32 = 18.0;
/// The facts line (mono, upper case).
pub const FACTS: f32 = 15.0;

/// Corners: cards (`--r-card`), tiles and panels (`--r-tile`).
pub const R: f32 = 12.0;
pub const R_PANEL: f32 = 18.0;
/// The spacing step.
pub const STEP: f32 = 8.0;

/// Where every page's words start (right of the rail) and end.
pub const LEFT: f32 = 136.0;
pub const RIGHT: f32 = 1824.0;
/// A page title's baseline (`.page-title` at the page's top, 26 px down).
pub const TITLE_Y: f32 = 78.0;

/// `--label`, `--label2`, `--label3`, `--sep`.
pub const INK: Color = WHITE;
pub const INK2: Color = [235, 235, 245, 153];
pub const INK3: Color = [235, 235, 245, 77];
pub const HAIR: Color = [255, 255, 255, 26];
/// `--l1`, `--l2`, `--l3`: the og's grey grounds.
pub const L1: Color = [28, 28, 30, 255];
pub const L2: Color = [44, 44, 46, 255];
pub const L3: Color = [58, 58, 60, 255];
/// `--fill`: a quiet control's ground.
pub const FILL: Color = [118, 118, 128, 61];
/// A row's own ground when it is not focused.
pub const LIFT: Color = L1;

/// Buttons (`html.tv .btn`: 18 px, padding 14 × 30) are this tall.
pub const CONTROL_H: f32 = 51.0;
/// Chips (`html.tv .chip`: 18 px, padding 11 × 22, a 1 px edge).
pub const CHIP_H: f32 = 47.0;

const NEBULA_RED: Color = [229, 9, 20, 255];

thread_local! {
    static ACCENT: Cell<Color> = const { Cell::new(NEBULA_RED) };
}

/// The profile's accent, read once a frame (see `App::draw`).
pub fn set_accent(hex: &str) {
    ACCENT.with(|a| a.set(parse_hex(hex).unwrap_or(NEBULA_RED)));
}

pub fn accent() -> Color {
    ACCENT.with(|a| a.get())
}

/// "#E50914" → its colour. Only six hex digits count.
pub fn parse_hex(hex: &str) -> Option<Color> {
    let h = hex.trim().strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([v(0)?, v(2)?, v(4)?, 255])
}


/// The facts line: parts, upper case, a middle dot between ("2014 · 2H 49M · IMDB 8.7"). Empty parts drop out.
pub fn facts(parts: &[&str]) -> String {
    parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).map(|p| p.to_uppercase()).collect::<Vec<_>>().join(" \u{b7} ")
}

pub fn draw_facts(r: &mut Renderer, t: &mut Text, s: f32, x: f32, y: f32, line: &str, c: Color) -> f32 {
    t.draw(r, MONO, px(FACTS, s), x * s, y * s, line, c) / s
}

/// A page's title, where the og puts it (`.page-title`). Its pages carry no eyebrow: the words a page used
/// to put there (a count, a section) are not drawn.
pub fn header(r: &mut Renderer, t: &mut Text, s: f32, _eyebrow: &str, title: &str) {
    t.draw(r, BOLD, px(TITLE, s), LEFT * s, TITLE_Y * s, title, INK);
}

/// The og's page subtitle under the title (`.sub`: 19 px, `--label2`), its baseline at `y`.
pub fn subtitle(r: &mut Renderer, t: &mut Text, s: f32, y: f32, words: &str) {
    t.draw(r, REGULAR, px(19.0, s), LEFT * s, y * s, words, INK2);
}

pub fn hairline(r: &mut Renderer, s: f32, x: f32, y: f32, w: f32) {
    r.fill(x * s, y * s, w * s, (1.0 * s).max(1.0), HAIR);
}

/// How wide a button with `label` is (`html.tv .btn`: 18 px 600, 30 px each side).
pub fn button_w(t: &mut Text, s: f32, label: &str) -> f32 {
    t.width(SEMIBOLD, px(SMALL, s), label) / s + 60.0
}

/// The og's focus mark around a pill: a white ring 3 px wide, outside a 3 px gap of the page's black when
/// the pill is white itself (`0 0 0 3px var(--bg), 0 0 0 6px #fff`), at its edge otherwise.
pub fn pill_focus(r: &mut Renderer, s: f32, x: f32, y: f32, w: f32, h: f32, white: bool) {
    let o = if white { 6.0 } else { 3.0 };
    if white {
        r.ring((x - 3.0) * s, (y - 3.0) * s, (w + 6.0) * s, (h + 6.0) * s, (h / 2.0 + 3.0) * s, 3.0 * s, BLACK);
    }
    r.ring((x - o) * s, (y - o) * s, (w + 2.0 * o) * s, (h + 2.0 * o) * s, (h / 2.0 + o) * s, 3.0 * s, WHITE);
}

/// A button. `primary` = the page's main action (a white pill with black words); the rest are outlined
/// (`.btn.ghost`). Focused: the og's ring around it. `spot`: its pointer spot. Returns its width.
#[allow(clippy::too_many_arguments)]
pub fn button(r: &mut Renderer, t: &mut Text, s: f32, x: f32, y: f32, label: &str, primary: bool, focused: bool, spot: Option<u64>) -> f32 {
    let w = button_w(t, s, label);
    let (h, rad) = (CONTROL_H, CONTROL_H / 2.0);
    if primary {
        r.rrect(x * s, y * s, w * s, h * s, rad * s, WHITE);
    } else {
        r.ring(x * s, y * s, w * s, h * s, rad * s, (1.0 * s).max(1.0), [255, 255, 255, 71]);
    }
    if focused {
        pill_focus(r, s, x, y, w, h, primary);
    }
    let ink = if primary { BLACK } else { INK };
    t.draw(r, SEMIBOLD, px(SMALL, s), (x + 30.0) * s, (y + 14.0 + 1.005 * SMALL) * s, label, ink);
    if let Some(id) = spot {
        crate::point::spot(x * s, y * s, w * s, h * s, id);
    }
    w
}

/// A button for something in force ("In My List"): an outlined pill with a check before the words.
#[allow(clippy::too_many_arguments)]
pub fn button_marked(r: &mut Renderer, t: &mut Text, s: f32, x: f32, y: f32, label: &str, focused: bool, spot: Option<u64>) -> f32 {
    let marked = format!("\u{2713} {label}");
    button(r, t, s, x, y, &marked, false, focused, spot)
}

/// How wide a chip with `label` is (`html.tv .chip`: 18 px 500, 22 px each side).
pub fn chip_w(t: &mut Text, s: f32, label: &str) -> f32 {
    t.width(MEDIUM, px(SMALL, s), label) / s + 46.0
}

/// A chip (`.chip`): words in an outlined pill, filled white when `on`; focused, a soft white ring
/// (`0 0 0 4px rgba(255,255,255,.35)`) and white words. Returns its width.
#[allow(clippy::too_many_arguments)]
pub fn chip(r: &mut Renderer, t: &mut Text, s: f32, x: f32, y: f32, label: &str, on: bool, focused: bool, spot: Option<u64>) -> f32 {
    let w = chip_w(t, s, label);
    let (h, rad) = (CHIP_H, CHIP_H / 2.0);
    if on {
        r.rrect(x * s, y * s, w * s, h * s, rad * s, WHITE);
    } else {
        r.ring(x * s, y * s, w * s, h * s, rad * s, (1.0 * s).max(1.0), HAIR);
    }
    if focused {
        r.ring((x - 4.0) * s, (y - 4.0) * s, (w + 8.0) * s, (h + 8.0) * s, (rad + 4.0) * s, 4.0 * s, [255, 255, 255, 89]);
    }
    let ink = if on { BLACK } else if focused { INK } else { INK2 };
    t.draw(r, MEDIUM, px(SMALL, s), (x + 23.0) * s, (y + 12.0 + 1.005 * SMALL) * s, label, ink);
    if let Some(id) = spot {
        crate::point::spot(x * s, y * s, w * s, h * s, id);
    }
    w
}

/// Filters, seasons, groups: the og's row of chips, the chosen one filled. `spot(i)` names each one's
/// pointer spot. Returns each one's (x, width).
#[allow(clippy::too_many_arguments)]
pub fn tabs(r: &mut Renderer, t: &mut Text, s: f32, x: f32, y: f32, labels: &[String], chosen: usize, focused: Option<usize>, spot: &dyn Fn(usize) -> u64) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    let mut at = x;
    for (i, label) in labels.iter().enumerate() {
        let w = chip(r, t, s, at, y, label, i == chosen, focused == Some(i), Some(spot(i)));
        out.push((at, w));
        at += w + STEP;
    }
    out
}

/// A row of a list (the og's `.set-row`/`.addon` rows): its grey ground, a white ring when focused, and its
/// two inks.
pub fn row(r: &mut Renderer, s: f32, x: f32, y: f32, w: f32, h: f32, focused: bool) -> (Color, Color) {
    r.rrect(x * s, y * s, w * s, h * s, R * s, if focused { L2 } else { L1 });
    if focused {
        r.ring((x - 3.0) * s, (y - 3.0) * s, (w + 6.0) * s, (h + 6.0) * s, (R + 3.0) * s, 3.0 * s, WHITE);
    }
    (INK, INK2)
}

/// The CHOSEN mark: an accent dot, for a value or a track in force.
pub fn chosen_dot(r: &mut Renderer, s: f32, cx: f32, cy: f32) {
    r.rrect((cx - 6.0) * s, (cy - 6.0) * s, 12.0 * s, 12.0 * s, 6.0 * s, accent());
}

/// The same mark on a row that may be the white slab: black there (a pale accent, white or ice, would vanish).
pub fn chosen_dot_on(r: &mut Renderer, s: f32, cx: f32, cy: f32, slab: bool) {
    r.rrect((cx - 6.0) * s, (cy - 6.0) * s, 12.0 * s, 12.0 * s, 6.0 * s, if slab { BLACK } else { accent() });
}

/// The og's focus ring around a picture: 3 px of white at its edge (`0 0 0 3px #fff`).
pub fn picture_ring(r: &mut Renderer, s: f32, x: f32, y: f32, w: f32, h: f32) {
    let o = 3.0;
    r.ring((x - o) * s, (y - o) * s, (w + 2.0 * o) * s, (h + 2.0 * o) * s, (R + o) * s, 3.0 * s, WHITE);
}

/// A short note at the foot of a page (what a press did, what went wrong).
pub fn toast(r: &mut Renderer, t: &mut Text, s: f32, text: &str) {
    let w = t.width(MEDIUM, px(SMALL, s), text) / s + 64.0;
    r.rrect(LEFT * s, 976.0 * s, w * s, 60.0 * s, 30.0 * s, [36, 36, 40, 250]);
    r.rrect((LEFT + 26.0) * s, 1000.0 * s, 12.0 * s, 12.0 * s, 6.0 * s, accent());
    t.draw(r, MEDIUM, px(SMALL, s), (LEFT + 48.0) * s, 1013.0 * s, text, INK);
}

/// Body text, wrapped, from `y`; returns where it ended.
#[allow(clippy::too_many_arguments)]
pub fn para(r: &mut Renderer, t: &mut Text, s: f32, x: f32, y: f32, w: f32, text: &str, c: Color, lines: usize) -> f32 {
    let mut y = y;
    for line in t.wrap(REGULAR, px(BODY, s), text, w * s, lines) {
        t.draw(r, REGULAR, px(BODY, s), x * s, y * s, &line, c);
        y += BODY * 1.45;
    }
    y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accent_and_the_facts_line() {
        assert_eq!(parse_hex("#E50914"), Some([229, 9, 20, 255]));
        assert_eq!(parse_hex("#f2f2f7"), Some([242, 242, 247, 255]));
        assert_eq!(parse_hex("red"), None);
        assert_eq!(parse_hex("#12345"), None);
        set_accent("#F2F2F7");
        assert_eq!(accent(), [242, 242, 247, 255]);
        set_accent("nonsense");
        assert_eq!(accent(), NEBULA_RED);
        assert_eq!(facts(&["2014", "", "2h 49m", "IMDb 8.7"]), "2014 \u{b7} 2H 49M \u{b7} IMDB 8.7");
    }
}
