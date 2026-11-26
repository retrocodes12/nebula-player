//! A poster card as Home draws it: the picture, the focus ring, its name and
//! one facts line under it, and for something half watched an accent bar.
use crate::addon::Item;
use crate::render::{alpha, Renderer, WHITE};
use crate::text::{Text, MEDIUM, MONO, SEMIBOLD};
use crate::theme::{self, FACTS, INK2, INK3, SMALL};
use crate::ui::{px, PLATE};

pub const CARD_W: f32 = 250.0;
pub const CARD_H: f32 = 375.0;
const RADIUS: f32 = 10.0;
/// How much the focused card grows.
const ZOOM: f32 = 0.04;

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

/// Draws a Home card, noting that its picture was used this frame.
#[allow(clippy::too_many_arguments)]
pub fn draw_card(r: &mut Renderer, _t: &mut Text, card: &mut Card, x: f32, y: f32, s: f32, zoom: f32, now: f32, frame: u64) {
    let shown = match &mut card.tex {
        Tex::Ready { tex, at, used } => {
            *used = frame;
            Some((*tex, ((now - *at) / 0.25).clamp(0.0, 1.0)))
        }
        _ => None,
    };
    // Home's posters carry no caption (the hero above says what the focused one is).
    draw_art(r, card.part, shown, x, y, s, zoom);
}

/// A wide card for something half watched: the backdrop, the title over it,
/// how much is left in a corner, and a bar along the bottom.
#[allow(clippy::too_many_arguments)]
pub fn draw_wide(r: &mut Renderer, t: &mut Text, card: &mut Card, x: f32, y: f32, s: f32, zoom: f32, now: f32, frame: u64) {
    let shown = match &mut card.tex {
        Tex::Ready { tex, at, used } => {
            *used = frame;
            Some((*tex, ((now - *at) / 0.25).clamp(0.0, 1.0)))
        }
        _ => None,
    };
    let (bw, bh) = (410.0, 231.0);
    let k = 1.0 + ZOOM * 0.6 * zoom;
    let (w, h) = (bw * k, bh * k);
    let (cx, cy) = (x - (w - bw) / 2.0, y - (h - bh) / 2.0);
    let rad = RADIUS * s;
    if shown.map_or(true, |(_, a)| a < 1.0) {
        r.rrect(cx * s, cy * s, w * s, h * s, rad, PLATE);
    }
    if let Some((tex, a)) = shown {
        r.image(tex, cx * s, cy * s, w * s, h * s, rad, [0.0, 0.0, 1.0, 1.0], alpha(WHITE, a));
    }
    // The foot darkens so the name reads on any picture.
    let (clear, shade) = ([0, 0, 0, 0], [0, 0, 0, 210]);
    r.gradient(cx * s, (cy + h * 0.4) * s, w * s, h * 0.6 * s - rad, [clear, clear, shade, shade]);
    r.rrect(cx * s, (cy + h) * s - rad * 2.0, w * s, rad * 2.0, rad, shade);
    let name = card.label.get_or_insert_with(|| vec![t.ellipsis(SEMIBOLD, px(SMALL, s), &card.item.name, (bw - 44.0) * s, false)]);
    t.draw(r, SEMIBOLD, px(SMALL, s), (cx + 20.0) * s, (cy + h - 52.0) * s, &name[0], WHITE);
    // How much is left, in the facts line's voice.
    t.draw(r, MONO, px(FACTS, s), (cx + 20.0) * s, (cy + h - 26.0) * s, &card.item.note.to_uppercase(), [255, 255, 255, 190]);
    let (bx, by, bar) = ((cx + 20.0) * s, (cy + h - 14.0) * s, (w - 40.0) * s);
    r.rrect(bx, by, bar, 4.0 * s, 2.0 * s, [255, 255, 255, 60]);
    r.rrect(bx, by, (bar * card.part).max(4.0 * s), 4.0 * s, 2.0 * s, theme::accent());
    ring(r, s, cx, cy, w, h, zoom);
}

/// The focus ring around a picture, faded in with the focus.
fn ring(r: &mut Renderer, s: f32, x: f32, y: f32, w: f32, h: f32, zoom: f32) {
    if zoom > 0.01 {
        let o = 6.0;
        r.ring((x - o) * s, (y - o) * s, (w + 2.0 * o) * s, (h + 2.0 * o) * s, (RADIUS + o) * s, 3.0 * s, alpha(WHITE, zoom));
    }
}

/// A poster with its rating, watched bar, focus ring and label. `shown` = its
/// texture and how far its fade-in has come; `zoom` = how focused it is (0 to 1).
#[allow(clippy::too_many_arguments)]
pub fn draw_poster(r: &mut Renderer, t: &mut Text, item: &Item, label: &mut Option<Vec<String>>, part: f32, shown: Option<(u32, f32)>, x: f32, y: f32, s: f32, zoom: f32) {
    let (cy, h) = draw_art(r, part, shown, x, y, s, zoom);
    // Under it: the name (two lines at most) and one facts line.
    let lines = label.get_or_insert_with(|| t.wrap(MEDIUM, px(SMALL, s), &item.name, (CARD_W - 6.0) * s, 2));
    let ink = if zoom > 0.5 { WHITE } else { INK2 };
    let mut ly = cy + h + 36.0;
    for line in lines.iter() {
        t.draw(r, MEDIUM, px(SMALL, s), (x + 3.0) * s, ly * s, line, ink);
        ly += 26.0;
    }
    let rating = if item.rating.is_empty() { String::new() } else { format!("\u{2605} {}", item.rating) };
    theme::draw_facts(r, t, s, x + 3.0, ly + 2.0, &theme::facts(&[&item.year, &rating]), INK3);
}

/// A poster's picture, watched bar and focus ring. Returns where its picture ends: (top, height).
fn draw_art(r: &mut Renderer, part: f32, shown: Option<(u32, f32)>, x: f32, y: f32, s: f32, zoom: f32) -> (f32, f32) {
    let k = 1.0 + ZOOM * zoom;
    let (w, h) = (CARD_W * k, CARD_H * k);
    let (cx, cy) = (x - (w - CARD_W) / 2.0, y - (h - CARD_H) / 2.0);
    let rad = RADIUS * s;
    if shown.map_or(true, |(_, a)| a < 1.0) {
        r.rrect(cx * s, cy * s, w * s, h * s, rad, PLATE);
    }
    if let Some((tex, a)) = shown {
        r.image(tex, cx * s, cy * s, w * s, h * s, rad, [0.0, 0.0, 1.0, 1.0], alpha(WHITE, a));
    }
    if part > 0.0 {
        let (bx, by, bw) = ((cx + 14.0) * s, (cy + h - 20.0) * s, (w - 28.0) * s);
        r.rrect(bx, by, bw, 6.0 * s, 3.0 * s, [255, 255, 255, 70]);
        r.rrect(bx, by, (bw * part).max(6.0 * s), 6.0 * s, 3.0 * s, theme::accent());
    }
    ring(r, s, cx, cy, w, h, zoom);
    (cy, h)
}
