//! A card the og's way on a TV (`.card` in a `.hrow`): the picture in a 12 px
//! corner with a faint inner edge, its rating in a corner, the name (two lines at
//! most) and the year under it; the lit one grows 4 % with a white ring. A
//! half-watched title is a wide card: its backdrop, how much is left in a pill,
//! its name over a dark foot and a white bar.
use crate::addon::Item;
use crate::render::{alpha, Renderer, WHITE};
use crate::text::{Text, MEDIUM, MONO, REGULAR, SEMIBOLD};
use crate::theme::{self, INK2, INK3};
use crate::ui::px;

pub const CARD_W: f32 = 250.0;
pub const CARD_H: f32 = 375.0;
const RADIUS: f32 = 12.0;
/// How much the focused card grows (`--fzoom`).
const ZOOM: f32 = 0.04;
const WIDE_W: f32 = 400.0;
const WIDE_H: f32 = 225.0;

pub enum Tex {
    None,
    Asked,
    Ready { tex: u32, at: f32, used: u64 },
    Failed,
}

pub struct Card {
    pub item: Item,
    pub tex: Tex,
    pub label: Option<Vec<String>>,
    /// How much of it has been watched, 0 to 1 (0 = not started: no bar).
    pub part: f32,
}

fn shown_of(tex: &mut Tex, now: f32, frame: u64) -> Option<(u32, f32)> {
    match tex {
        Tex::Ready { tex, at, used } => {
            *used = frame;
            Some((*tex, ((now - *at) / 0.25).clamp(0.0, 1.0)))
        }
        _ => None,
    }
}

/// Draws a Home card, noting that its picture was used this frame. True when its caption takes two lines.
#[allow(clippy::too_many_arguments)]
pub fn draw_card(r: &mut Renderer, t: &mut Text, card: &mut Card, x: f32, y: f32, s: f32, zoom: f32, now: f32, frame: u64) -> bool {
    let shown = shown_of(&mut card.tex, now, frame);
    draw_poster(r, t, &card.item, &mut card.label, card.part, shown, x, y, s, zoom)
}

/// A wide card for something half watched (`.card.cw`): the backdrop, the time left in a pill at its top
/// right, the name over a dark foot, and a white bar along it. Never two lines (returns false).
#[allow(clippy::too_many_arguments)]
pub fn draw_wide(r: &mut Renderer, t: &mut Text, card: &mut Card, x: f32, y: f32, s: f32, zoom: f32, now: f32, frame: u64) -> bool {
    let shown = shown_of(&mut card.tex, now, frame);
    let k = 1.0 + ZOOM * zoom;
    let (w, h) = (WIDE_W * k, WIDE_H * k);
    let (cx, cy) = (x - (w - WIDE_W) / 2.0, y - (h - WIDE_H) / 2.0);
    let rad = RADIUS * s;
    if shown.map_or(true, |(_, a)| a < 1.0) {
        r.rrect(cx * s, cy * s, w * s, h * s, rad, theme::L1);
    }
    if let Some((tex, a)) = shown {
        r.image(tex, cx * s, cy * s, w * s, h * s, rad, [0.0, 0.0, 1.0, 1.0], alpha(WHITE, a));
    }
    // `.cw-shade`: the lower 64 % darkens to 74 % black.
    let (clear, shade) = ([0, 0, 0, 0], [0, 0, 0, 189]);
    r.gradient(cx * s, (cy + h * 0.36) * s, w * s, (h * 0.64) * s - rad, [clear, clear, shade, shade]);
    r.rrect(cx * s, (cy + h) * s - rad * 2.0, w * s, rad * 2.0, rad, shade);
    // How much is left, in a pill at the top right (`html.tv .cw-left`).
    let left = card.item.note.rsplit(" \u{b7} ").next().unwrap_or("").to_string();
    if !left.is_empty() {
        let lw = t.width(MEDIUM, px(15.0, s), &left) / s + 26.0;
        let (px0, py0, ph) = (cx + w - 14.0 * k - lw, cy + 14.0 * k, 33.5);
        r.rrect(px0 * s, py0 * s, lw * s, ph * s, ph / 2.0 * s, [28, 28, 30, 230]);
        r.ring(px0 * s, py0 * s, lw * s, ph * s, ph / 2.0 * s, (1.0 * s).max(1.0), [255, 255, 255, 31]);
        t.draw(r, MEDIUM, px(15.0, s), (px0 + 13.0) * s, (py0 + 7.0 + 15.1) * s, &left, WHITE);
    }
    // The name (`.cw-name`: 21 px, 600) 32 px over the foot, the bar 18 px over it.
    let name = card.label.get_or_insert_with(|| vec![t.ellipsis(SEMIBOLD, px(21.0, s), &card.item.name, (WIDE_W - 36.0) * s, false)]);
    t.draw(r, SEMIBOLD, px(21.0, s), (cx + 18.0 * k) * s, (cy + h - 32.0 * k - 27.3 + 21.1) * s, &name[0], WHITE);
    let (bx, by, bar) = ((cx + 18.0 * k) * s, (cy + h - 18.0 * k - 4.0) * s, (w - 36.0 * k) * s);
    r.rrect(bx, by, bar, 4.0 * s, 2.0 * s, [255, 255, 255, 71]);
    r.rrect(bx, by, (bar * card.part).max(4.0 * s), 4.0 * s, 2.0 * s, WHITE);
    ring(r, s, cx, cy, w, h, zoom);
    false
}

/// The og's focus mark on a picture: 3 px of white at its edge, faded in with the focus.
fn ring(r: &mut Renderer, s: f32, x: f32, y: f32, w: f32, h: f32, zoom: f32) {
    if zoom > 0.01 {
        let o = 3.0;
        r.ring((x - o) * s, (y - o) * s, (w + 2.0 * o) * s, (h + 2.0 * o) * s, (RADIUS + o) * s, 3.0 * s, alpha(WHITE, zoom));
    }
}

/// A poster with its rating, watched bar, focus ring and caption. `shown` = its texture and how far its
/// fade-in has come; `zoom` = how focused it is (0 to 1). True when its caption takes two lines.
#[allow(clippy::too_many_arguments)]
pub fn draw_poster(r: &mut Renderer, t: &mut Text, item: &Item, label: &mut Option<Vec<String>>, part: f32, shown: Option<(u32, f32)>, x: f32, y: f32, s: f32, zoom: f32) -> bool {
    let (cy, h, k) = draw_art(r, part, shown, x, y, s, zoom);
    if !item.rating.is_empty() {
        let words = format!("\u{2605} {}", item.rating);
        let w = t.width(MONO, px(13.0, s), &words) / s + 16.0;
        let cw = CARD_W * k;
        let cx = x - (cw - CARD_W) / 2.0;
        let (bx, by) = (cx + cw - 6.0 * k - w, cy + 6.0 * k);
        r.rrect(bx * s, by * s, w * s, 25.0 * s, 6.0 * s, [0, 0, 0, 158]);
        t.draw(r, MONO, px(13.0, s), (bx + 8.0) * s, (by + 4.0 + 13.1) * s, &words, WHITE);
    }
    // Under it (`.card-label`, `.card-sub`): the name in two lines at most, the year.
    let lines = label.get_or_insert_with(|| t.wrap(MEDIUM, px(17.0, s), &item.name, (CARD_W - 4.0) * s, 2));
    let ink = if zoom > 0.5 { WHITE } else { INK2 };
    let lx = x - (CARD_W * k - CARD_W) / 2.0 + 2.0;
    let mut ly = cy + h + 9.0;
    for line in lines.iter() {
        t.draw(r, MEDIUM, px(17.0, s), lx * s, (ly + 17.5) * s, line, ink);
        ly += 22.95;
    }
    if !item.year.is_empty() {
        t.draw(r, REGULAR, px(15.0, s), lx * s, (ly + 2.0 + 15.1) * s, &item.year, INK3);
    }
    lines.len() > 1
}

/// A poster's picture, watched bar and focus ring. Returns where its picture is: (top, height, its growth).
fn draw_art(r: &mut Renderer, part: f32, shown: Option<(u32, f32)>, x: f32, y: f32, s: f32, zoom: f32) -> (f32, f32, f32) {
    let k = 1.0 + ZOOM * zoom;
    let (w, h) = (CARD_W * k, CARD_H * k);
    let (cx, cy) = (x - (w - CARD_W) / 2.0, y - (h - CARD_H) / 2.0);
    let rad = RADIUS * s;
    if shown.map_or(true, |(_, a)| a < 1.0) {
        r.rrect(cx * s, cy * s, w * s, h * s, rad, theme::L1);
    }
    if let Some((tex, a)) = shown {
        r.image(tex, cx * s, cy * s, w * s, h * s, rad, [0.0, 0.0, 1.0, 1.0], alpha(WHITE, a));
    }
    // `.thumb`'s faint inner edge.
    r.ring(cx * s, cy * s, w * s, h * s, rad, (1.0 * s).max(1.0), [255, 255, 255, 20]);
    if part > 0.0 {
        // `.prog`: 8 px in from the sides and the foot, 4 tall, white on a quarter white.
        let (bx, by, bw) = ((cx + 8.0) * s, (cy + h - 12.0) * s, (w - 16.0) * s);
        r.rrect(bx, by, bw, 4.0 * s, 2.0 * s, [255, 255, 255, 66]);
        r.rrect(bx, by, (bw * part).max(4.0 * s), 4.0 * s, 2.0 * s, WHITE);
    }
    ring(r, s, cx, cy, w, h, zoom);
    (cy, h, k)
}
