//! Drawing Home the og's way on a TV (`html.tv #view-home`): a black page; the hero
//! fixed at the top (475 px), the lit title's backdrop cut to fill it and fading
//! into the page on the left and at the foot, its facts in mono, its logo or name,
//! three lines of its story and its buttons; the rows under it, the lit row's head
//! 6 px under the hero, captioned posters, the rail's icons over everything.
use super::*;
use crate::text::{BOLD, MEDIUM};

/// The og's page is black (`--bg`): the frame is cleared to it (`App::ground`).
pub const BG: crate::render::Color = [0, 0, 0, 255];
/// Where the hero's picture starts (right of the rail) and how tall the hero is (`html.tv #homeHero`: 44vh, 475 at 1080).
const ART_X: f32 = 80.0;
pub(super) const HERO_BOX: f32 = 475.0;
/// The rows' own window starts under the hero (its 4 px margin).
pub(super) const ROWS_TOP: f32 = 479.0;

/// The og's line over the hero's title: "MOVIE · COMEDY · DRAMA · 1H 49M · 2026" (and "★ 8.4" for a card the
/// remote is on), or for a half-watched title what is left ("S1 E3 · 20M LEFT").
pub(super) fn og_facts(item: &Item, featured: bool) -> String {
    if !item.note.is_empty() {
        return item.note.to_uppercase();
    }
    let mut parts: Vec<String> = item.facts.split(" \u{b7} ").map(str::to_string).filter(|p| !p.is_empty()).collect();
    if !featured && !item.rating.is_empty() {
        parts.push(format!("\u{2605} {}", item.rating));
    }
    parts.join(" \u{b7} ")
}

/// A picture of shape `k` (width over height) cut to fill a box of `w` × `h`, `focus_y` of the way down (CSS
/// `object-fit: cover; object-position: center <focus_y>`): the part of it to draw.
pub fn cover_uv(k: f32, w: f32, h: f32, focus_y: f32) -> [f32; 4] {
    let boxk = w / h;
    if k > boxk {
        let part = boxk / k;
        let x0 = (1.0 - part) / 2.0;
        [x0, 0.0, x0 + part, 1.0]
    } else {
        let part = k / boxk;
        let y0 = (1.0 - part) * focus_y;
        [0.0, y0, 1.0, y0 + part]
    }
}

impl Home {
    pub fn draw(&mut self, r: &mut Renderer, t: &mut Text) {
        let s = self.s;
        self.draw_hero(r, t);
        let (now, frame, focus_row) = (self.now, self.frame, self.focus_row);
        // While the rail or the hero's buttons have the focus no card is lit.
        let on_page = if self.rail_open || self.feat.button.is_some() { 0.0 } else { 1.0 };
        let (focus_id, prev_id, focus_t, prev_t) = (self.focus_id, self.prev_id, self.focus_t * on_page, self.prev_t * on_page);
        // The rows scroll in their own window under the hero (`#homeRows`).
        r.clip(Some([0.0, ROWS_TOP * s, 1920.0 * s, (1080.0 - ROWS_TOP) * s]));
        let oy = -self.scroll_y;
        for ri in 0..self.rows.len() {
            let head = self.row_top(ri) + oy;
            let row = &mut self.rows[ri];
            let (pitch, wide) = (row.pitch(), row.wide());
            if head > 1080.0 || head + row.height() < ROWS_TOP {
                continue;
            }
            // The head: the row's name, "from <add-on>" under it, "See all ›" at the right (`.rowhead`).
            t.draw(r, SEMIBOLD, px(26.0, s), CONTENT_X * s, (head + 26.1) * s, &row.title, WHITE);
            if !row.from.is_empty() {
                t.draw(r, REGULAR, px(15.0, s), CONTENT_X * s, (head + 39.0 + 15.1) * s, &format!("from {}", row.from), theme::INK2);
            }
            if row.more.is_some() {
                let words = "See all \u{203a}";
                let w = t.width(MEDIUM, px(17.0, s), words) / s;
                let (bx, by, bw, bh) = (1864.0 - w - 20.0, head + 3.0, w + 20.0, 34.0);
                let lit = ri == focus_row && row.see_all;
                if lit && on_page > 0.0 {
                    r.ring((bx - 4.0) * s, (by - 4.0) * s, (bw + 8.0) * s, (bh + 8.0) * s, (bh / 2.0 + 4.0) * s, 4.0 * s, [255, 255, 255, 89]);
                }
                t.draw(r, MEDIUM, px(17.0, s), (bx + 10.0) * s, (by + 6.0 + 17.1) * s, words, if lit && on_page > 0.0 { WHITE } else { theme::INK2 });
                crate::point::spot(bx * s, by * s, bw * s, bh * s, crate::point::id(pointer::MORE, ri as u64));
            }
            let cards_y = head + row.head_h() + 6.0 + 14.0;
            let first = ((row.scroll - CONTENT_X) / pitch).floor().max(0.0) as usize;
            let mut on_top = None;
            let mut two = false;
            for col in first..row.cards.len() {
                let x = CONTENT_X + col as f32 * pitch - row.scroll;
                if x > 1920.0 {
                    break;
                }
                let (cw, ch) = if wide { (WIDE_W, WIDE_H) } else { (CARD_W, CARD_H) };
                crate::point::spot(x * s, cards_y * s, cw * s, ch * s, crate::point::id(pointer::CARD, crate::point::pair(ri, col)));
                let id = Some((row.order, col));
                let zoom = if id == focus_id { focus_t } else if id == prev_id { prev_t } else { 0.0 };
                if id == focus_id {
                    on_top = Some((col, x, zoom));
                    continue;
                }
                let draw = if wide { draw_wide } else { draw_card };
                two |= draw(r, t, &mut row.cards[col], x, cards_y, s, zoom, now, frame);
            }
            if let Some((col, x, zoom)) = on_top {
                let draw = if wide { draw_wide } else { draw_card };
                two |= draw(r, t, &mut row.cards[col], x, cards_y, s, zoom, now, frame);
            }
            row.two_lines |= two;
        }
        r.clip(None);
        if self.rows.is_empty() && !self.message.is_empty() {
            t.draw(r, REGULAR, px(20.0, s), CONTENT_X * s, (ROWS_TOP + 60.0) * s, &self.message, theme::INK2);
        }
    }

    fn draw_hero(&mut self, r: &mut Renderer, t: &mut Text) {
        let (s, now) = (self.s, self.now);
        let logo = self.hero_logo();
        let hero = &mut self.hero;
        let (aw, ah) = (1920.0 - ART_X, HERO_BOX);
        let fade = ((now - hero.tex_at) / 0.4).clamp(0.0, 1.0);
        if hero.old != 0 && fade >= 1.0 {
            r.delete_texture(hero.old);
            hero.old = 0;
        }
        for (tex, k, a) in [(hero.old, hero.old_k, hero.old_alpha(now)), (hero.tex, hero.tex_k, fade)] {
            if tex != 0 {
                r.image(tex, ART_X * s, 0.0, aw * s, ah * s, 0.0, cover_uv(k, aw, ah, 0.2), alpha(WHITE, a));
            }
        }
        // `html.tv .hf-art::before`: the page's black from the left, fading out by 72 %; `::after`: clear to 42 %
        // of the way down, then to the page's black at the foot.
        let k = |a: f32| alpha(BG, a);
        let stops_x = [(0.0, 1.0), (0.24, 0.78), (0.52, 0.28), (0.72, 0.0)];
        // Bands meet on whole pixels: two bands sharing a pixel darkened it into a line.
        for w in stops_x.windows(2) {
            let (x0, x1) = (((ART_X + aw * w[0].0) * s).round(), ((ART_X + aw * w[1].0) * s).round());
            r.gradient(x0, 0.0, x1 - x0, (ah * s).round(), [k(w[0].1), k(w[1].1), k(w[1].1), k(w[0].1)]);
        }
        let stops_y = [(0.42, 0.0), (0.76, 0.58), (1.0, 1.0)];
        for w in stops_y.windows(2) {
            let (y0, y1) = ((ah * w[0].0 * s).round(), (ah * w[1].0 * s).round());
            r.gradient((ART_X * s).round(), y0, (aw * s).round(), y1 - y0, [k(w[0].1), k(w[0].1), k(w[1].1), k(w[1].1)]);
        }
        let ta = ((now - hero.text_at) / 0.22).clamp(0.0, 1.0);
        let feat = &self.feat;
        let on_feat = feat.button.is_some();
        let logo = logo.map(|(tex, wh, a)| {
            let (lw, lh) = (wh.0 as f32 / s, wh.1 as f32 / s);
            let k = (520.0 / lw).min(170.0 / lh).min(1.0);
            (tex, lw * k, lh * k, a)
        });
        // `.hf-info` stands on the hero's foot (28 px up), built upwards: buttons, story, logo or name, facts.
        let buttons_y = HERO_BOX - 28.0 - 59.0;
        let desc_h = if hero.desc.is_empty() { 0.0 } else { hero.desc.len() as f32 * 31.0 + 14.0 };
        let head_h = logo.map_or(hero.title.len() as f32 * 64.48 + 12.0, |(_, _, h, _)| h + 14.0);
        let mut y = buttons_y - desc_h - head_h - 19.5 - 10.0;
        if !hero.facts.is_empty() {
            t.draw(r, crate::text::MONO_WIDE, px(15.0, s), CONTENT_X * s, (y + 15.1) * s, &hero.facts, alpha([235, 235, 245, 199], ta));
        }
        y += 19.5 + 10.0;
        if let Some((tex, w, h, a)) = logo {
            r.image(tex, CONTENT_X * s, y * s, w * s, h * s, 0.0, [0.0, 0.0, 1.0, 1.0], alpha(WHITE, ta.min(a)));
            y += h + 14.0;
        } else {
            for line in &hero.title {
                t.draw(r, BOLD, px(theme::DISPLAY, s), CONTENT_X * s, (y + 54.25) * s, line, alpha(WHITE, ta));
                y += 64.48;
            }
            y += 12.0;
        }
        for line in &hero.desc {
            t.draw(r, REGULAR, px(20.0, s), CONTENT_X * s, (y + 22.6) * s, line, alpha([235, 235, 245, 209], ta));
            y += 31.0;
        }
        // The buttons: Resume for a half-watched title, else Details and My List; lit only while the focus is on them.
        let spot = |n: u64| Some(crate::point::id(pointer::HERO, n));
        let by = buttons_y + 4.0;
        let spotlit = feat.spot.is_some();
        let first = if hero.cw && (spotlit || !on_feat) { "Resume" } else { "Details" };
        let w = theme::button(r, t, s, CONTENT_X, by, first, true, feat.button == Some(0), spot(0));
        if !hero.cw || (on_feat && !spotlit) {
            let listed = if on_feat { feat.listed } else { hero.listed };
            let list = if listed { "\u{2713} In My List" } else { "+ My List" };
            theme::button(r, t, s, CONTENT_X + w + 10.0, by - 1.0, list, false, feat.button == Some(1), spot(1));
        }
        // The carousel's dots, at the hero's right (`.hf-dots`), only while it is the carousel on show.
        if on_feat && !spotlit && feat.items.len() > 1 {
            let n = feat.items.len();
            for i in 0..n {
                let dx = 1880.0 - (n - i) as f32 * 14.0;
                r.rrect(dx * s, (HERO_BOX - 52.0 - 6.0) * s, 6.0 * s, 6.0 * s, 3.0 * s, if i == feat.ix { WHITE } else { [255, 255, 255, 82] });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_cut_to_fill_the_hero() {
        // A 16:9 backdrop in the 1840 × 475 hero: all its width, a band 20 % of the way down.
        let uv = cover_uv(16.0 / 9.0, 1840.0, 475.0, 0.2);
        assert_eq!((uv[0], uv[2]), (0.0, 1.0));
        assert!((uv[1] - 0.1082).abs() < 0.001 && (uv[3] - 0.5672).abs() < 0.001, "{uv:?}");
        // A wide picture is cut at its sides, centred.
        let uv = cover_uv(5.0, 1840.0, 475.0, 0.2);
        assert!((uv[0] + uv[2] - 1.0).abs() < 0.001 && uv[1] == 0.0);
    }
}
