//! Nebula's look on the television, in one place. Five text sizes and one for
//! the mono facts line (nothing smaller is read from a sofa), two corner radii,
//! one spacing step, and one accent: the viewer's own (Settings › Appearance on
//! the other devices, the profile's `accent`), Nebula Red until one is chosen.
//!
//! Two marks, never mixed up:
//! - FOCUS, where the remote is: a white slab with black words on anything made
//!   of words, a white ring around a picture;
//! - CHOSEN, what is in force (a filter, a season, a track, a value): the
//!   accent, as a bar under it or a dot before it. Never a white fill.
//!
//! A pill is only a page's main action. Filters and seasons are words on a
//! hairline; genres and cast are words.
use crate::render::{Color, Renderer, BLACK, WHITE};
use crate::text::{Text, MEDIUM, MONO, REGULAR, SEMIBOLD};
use crate::ui::px;
use std::cell::Cell;

/// Text sizes, 1080p units.
pub const DISPLAY: f32 = 64.0;
pub const TITLE: f32 = 46.0;
pub const HEAD: f32 = 30.0;
pub const BODY: f32 = 24.0;
pub const SMALL: f32 = 20.0;
/// The facts line and eyebrows (mono, upper case).
pub const FACTS: f32 = 18.0;

/// Corners: pictures and slabs, panels.
pub const R: f32 = 10.0;
pub const R_PANEL: f32 = 20.0;
/// The spacing step.
pub const STEP: f32 = 8.0;

/// Where every page's words start (right of the rail) and end.
pub const LEFT: f32 = 136.0;
pub const RIGHT: f32 = 1824.0;
/// A page's eyebrow and title baselines.
pub const EYEBROW_Y: f32 = 96.0;
pub const TITLE_Y: f32 = 152.0;

pub const INK: Color = WHITE;
pub const INK2: Color = [255, 255, 255, 178];
pub const INK3: Color = [255, 255, 255, 122];
pub const HAIR: Color = [255, 255, 255, 30];
/// A row's own ground when it is not focused.
pub const LIFT: Color = [255, 255, 255, 12];

/// Controls are this tall.
pub const CONTROL_H: f32 = 56.0;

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

/// Words on the accent: black on a light one, white on a dark one.
#[cfg_attr(not(test), allow(dead_code))]
pub fn on_accent() -> Color {
    let [r, g, b, _] = accent();
    if 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32 > 160.0 {
        BLACK
    } else {
        WHITE
    }
}

/// The facts line: parts, upper case, a middle dot between ("2014 · 2H 49M · IMDB 8.7"). Empty parts drop out.
pub fn facts(parts: &[&str]) -> String {
    parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).map(|p| p.to_uppercase()).collect::<Vec<_>>().join(" \u{b7} ")
}

pub fn draw_facts(r: &mut Renderer, t: &mut Text, s: f32, x: f32, y: f32, line: &str, c: Color) -> f32 {
    t.draw(r, MONO, px(FACTS, s), x * s, y * s, line, c) / s
}

/// A page's eyebrow (mono, accent) and title, always in the same place.
pub fn header(r: &mut Renderer, t: &mut Text, s: f32, eyebrow: &str, title: &str) {
    if !eyebrow.is_empty() {
        t.draw(r, MONO, px(FACTS, s), LEFT * s, EYEBROW_Y * s, &eyebrow.to_uppercase(), accent());
    }
    t.draw(r, SEMIBOLD, px(TITLE, s), LEFT * s, TITLE_Y * s, title, INK);
}

pub fn hairline(r: &mut Renderer, s: f32, x: f32, y: f32, w: f32) {
    r.fill(x * s, y * s, w * s, (1.0 * s).max(1.0), HAIR);
}

/// How wide a button with `label` is.
pub fn button_w(t: &mut Text, s: f32, label: &str) -> f32 {
    t.width(SEMIBOLD, px(SMALL, s), label) / s + 56.0
}

/// A button. `primary` = the page's main action (a pill of light); the rest are outlined. Focused: a white slab.
/// `spot`: its pointer spot. Returns its width.
#[allow(clippy::too_many_arguments)]
pub fn button(r: &mut Renderer, t: &mut Text, s: f32, x: f32, y: f32, label: &str, primary: bool, focused: bool, spot: Option<u64>) -> f32 {
    let w = button_w(t, s, label);
    let (h, rad) = (CONTROL_H, CONTROL_H / 2.0);
    if focused {
        r.rrect(x * s, y * s, w * s, h * s, rad * s, WHITE);
    } else if primary {
        r.rrect(x * s, y * s, w * s, h * s, rad * s, [255, 255, 255, 40]);
    } else {
        r.ring(x * s, y * s, w * s, h * s, rad * s, (1.5 * s).max(1.0), [255, 255, 255, 80]);
    }
    let ink = if focused { BLACK } else { INK };
    t.draw(r, SEMIBOLD, px(SMALL, s), (x + 28.0) * s, (y + 35.0) * s, label, ink);
    if let Some(id) = spot {
        crate::point::spot(x * s, y * s, w * s, h * s, id);
    }
    w
}

/// A button for something in force ("In My List"): an accent dot inside it, before the words.
#[allow(clippy::too_many_arguments)]
pub fn button_marked(r: &mut Renderer, t: &mut Text, s: f32, x: f32, y: f32, label: &str, focused: bool, spot: Option<u64>) -> f32 {
    let w = button_w(t, s, label) + 22.0;
    let (h, rad) = (CONTROL_H, CONTROL_H / 2.0);
    if focused {
        r.rrect(x * s, y * s, w * s, h * s, rad * s, WHITE);
    } else {
        r.ring(x * s, y * s, w * s, h * s, rad * s, (1.5 * s).max(1.0), [255, 255, 255, 80]);
    }
    chosen_dot(r, s, x + 28.0, y + h / 2.0);
    t.draw(r, SEMIBOLD, px(SMALL, s), (x + 46.0) * s, (y + 35.0) * s, label, if focused { BLACK } else { INK });
    if let Some(id) = spot {
        crate::point::spot(x * s, y * s, w * s, h * s, id);
    }
    w
}

/// Filters, seasons, groups: words on a hairline. The chosen one has an accent bar under it; the focused one
/// is a white slab. `spot(i)` names each one's pointer spot. Returns each one's (x, width).
#[allow(clippy::too_many_arguments)]
pub fn tabs(r: &mut Renderer, t: &mut Text, s: f32, x: f32, y: f32, labels: &[String], chosen: usize, focused: Option<usize>, spot: &dyn Fn(usize) -> u64) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    let mut at = x;
    let h = 52.0;
    for (i, label) in labels.iter().enumerate() {
        let w = t.width(MEDIUM, px(BODY, s), label) / s + 36.0;
        let lit = focused == Some(i);
        if lit {
            r.rrect(at * s, y * s, w * s, h * s, R * s, WHITE);
        }
        let ink = if lit { BLACK } else if i == chosen { INK } else { INK3 };
        t.draw(r, MEDIUM, px(BODY, s), (at + 18.0) * s, (y + 34.0) * s, label, ink);
        if i == chosen {
            r.rrect((at + 18.0) * s, (y + h + 6.0) * s, (w - 36.0) * s, 4.0 * s, 2.0 * s, accent());
        }
        crate::point::spot(at * s, y * s, w * s, h * s, spot(i));
        out.push((at, w));
        at += w + STEP;
    }
    hairline(r, s, x, y + h + 14.0, at - x);
    out
}

/// A row of a list: its ground (a white slab when focused, a faint lift otherwise) and its two inks.
pub fn row(r: &mut Renderer, s: f32, x: f32, y: f32, w: f32, h: f32, focused: bool) -> (Color, Color) {
    r.rrect(x * s, y * s, w * s, h * s, R * s, if focused { WHITE } else { LIFT });
    if focused {
        (BLACK, [0, 0, 0, 170])
    } else {
        (INK, INK3)
    }
}

/// The CHOSEN mark: an accent dot, for a value or a track in force.
pub fn chosen_dot(r: &mut Renderer, s: f32, cx: f32, cy: f32) {
    r.rrect((cx - 6.0) * s, (cy - 6.0) * s, 12.0 * s, 12.0 * s, 6.0 * s, accent());
}

/// The same mark on a row that may be the white slab: black there (a pale accent, white or ice, would vanish).
pub fn chosen_dot_on(r: &mut Renderer, s: f32, cx: f32, cy: f32, slab: bool) {
    r.rrect((cx - 6.0) * s, (cy - 6.0) * s, 12.0 * s, 12.0 * s, 6.0 * s, if slab { BLACK } else { accent() });
}

/// A focus ring around a picture.
pub fn picture_ring(r: &mut Renderer, s: f32, x: f32, y: f32, w: f32, h: f32) {
    let o = 6.0;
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
        assert_eq!(on_accent(), BLACK);
        set_accent("nonsense");
        assert_eq!(accent(), NEBULA_RED);
        assert_eq!(on_accent(), WHITE);
        assert_eq!(facts(&["2014", "", "2h 49m", "IMDb 8.7"]), "2014 \u{b7} 2H 49M \u{b7} IMDB 8.7");
    }
}
