//! Drawing Home, Nuvio's way: a charcoal page, the hero fixed at the top (the
//! focused title's backdrop dissolving left and down, its logo or name, one line
//! of facts, its synopsis), the focused row right under it with the rows after
//! it below, plain posters, the rail's icons over everything.
use super::*;

/// The page's own ground (Nuvio's charcoal, not black).
/// Home's charcoal ground: the frame is cleared to it (`App::ground`), not painted over the clear, a whole
/// screen of fill a frame less for a TV's GPU.
pub const BG: crate::render::Color = [13, 13, 13, 255];
/// How far over the hero's foot the rows still show (a lit card grows a little past its row).
const ROW_EDGE: f32 = 24.0;

impl Home {
    pub fn draw(&mut self, r: &mut Renderer, t: &mut Text) {
        let s = self.s;
        let oy = -self.scroll_y;
        self.draw_hero(r, t, 0.0);
        let (now, frame, focus_row) = (self.now, self.frame, self.focus_row);
        // While the rail has the focus no card is lit.
        let on_page = if self.rail.focus.is_some() || self.feat.button.is_some() { 0.0 } else { 1.0 };
        let (focus_id, prev_id, focus_t, prev_t) = (self.focus_id, self.prev_id, self.focus_t * on_page, self.prev_t * on_page);
        let mut top = HERO_H;
        // Rows slide in and out under a line at the hero's foot (they went whole as they crossed it before: a jump).
        r.clip(Some([0.0, (HERO_H - ROW_EDGE) * s, 1920.0 * s, (1080.0 - HERO_H + ROW_EDGE) * s]));
        for (ri, row) in self.rows.iter_mut().enumerate() {
            let (ry, pitch, wide) = (top + oy, row.pitch(), row.wide());
            top += row.height();
            if ry > 1080.0 || ry + ROW_H < HERO_H - ROW_EDGE {
                continue;
            }
            // The row's name; where it comes from is said once, in Settings, not under every row.
            let lit = if ri == focus_row { WHITE } else { theme::INK2 };
            t.draw(r, SEMIBOLD, px(28.0, s), CONTENT_X * s, (ry + 36.0) * s, &row.title, lit);
            if row.more.is_some() {
                let w = t.width(crate::text::MONO, px(theme::FACTS, s), "SEE ALL");
                t.draw(r, crate::text::MONO, px(theme::FACTS, s), theme::RIGHT * s - w, (ry + 34.0) * s, "SEE ALL", if ri == focus_row { WHITE } else { theme::INK3 });
                crate::point::spot(theme::RIGHT * s - w - 12.0 * s, (ry + 6.0) * s, w + 24.0 * s, 40.0 * s, crate::point::id(pointer::MORE, ri as u64));
            }
            let first = ((row.scroll - CONTENT_X) / pitch).floor().max(0.0) as usize;
            let mut on_top = None;
            for col in first..row.cards.len() {
                let x = CONTENT_X + col as f32 * pitch - row.scroll;
                if x > 1920.0 {
                    break;
                }
                let (cw, ch) = if wide { (WIDE_W, WIDE_H) } else { (CARD_W, CARD_H) };
                crate::point::spot(x * s, (ry + CARDS_TOP) * s, cw * s, ch * s, crate::point::id(pointer::CARD, crate::point::pair(ri, col)));
                let id = Some((row.order, col));
                let zoom = if id == focus_id { focus_t } else if id == prev_id { prev_t } else { 0.0 };
                if id == focus_id {
                    on_top = Some((col, x, zoom));
                    continue;
                }
                let draw = if wide { draw_wide } else { draw_card };
                draw(r, t, &mut row.cards[col], x, ry + CARDS_TOP, s, zoom, now, frame);
            }
            if let Some((col, x, zoom)) = on_top {
                let draw = if wide { draw_wide } else { draw_card };
                draw(r, t, &mut row.cards[col], x, ry + CARDS_TOP, s, zoom, now, frame);
            }
        }
        r.clip(None);
        if self.rows.is_empty() && !self.message.is_empty() {
            t.draw(r, REGULAR, px(22.0, s), CONTENT_X * s, 560.0 * s, &self.message, INK_DIM);
        }
        // The rail sits over everything; rows slide away under it.
        self.rail.draw(r, t, s, 0);
        pointer::rail_spots(&self.rail, s);
    }

    fn draw_hero(&mut self, r: &mut Renderer, t: &mut Text, oy: f32) {
        let (s, now) = (self.s, self.now);
        if oy + HERO_IMG_H <= 0.0 {
            return;
        }
        let logo = self.hero_logo();
        let hero = &mut self.hero;
        let (iw, ix) = (HERO_IMG_H * 16.0 / 9.0, 1920.0 - HERO_IMG_H * 16.0 / 9.0);
        let fade = ((now - hero.tex_at) / 0.4).clamp(0.0, 1.0);
        if hero.old != 0 && fade >= 1.0 {
            r.delete_texture(hero.old);
            hero.old = 0;
        }
        for (tex, a) in [(hero.old, hero.old_alpha(now)), (hero.tex, fade)] {
            if tex != 0 {
                r.image(tex, ix * s, oy * s, iw * s, HERO_IMG_H * s, 0.0, [0.0, 0.0, 1.0, 1.0], alpha(WHITE, a));
            }
        }
        // The picture dissolves into the page on its left and bottom edges.
        let clear = alpha(BG, 0.0);
        r.gradient(ix * s - 1.0, oy * s, 520.0 * s, HERO_IMG_H * s, [BG, clear, clear, BG]);
        r.gradient(ix * s - 1.0, (oy + HERO_IMG_H - 320.0) * s, iw * s + 2.0, 321.0 * s, [clear, clear, BG, BG]);
        let ta = ((now - hero.text_at) / 0.22).clamp(0.0, 1.0);
        let feat = &self.feat;
        let on_feat = feat.button.is_some();
        let logo = logo.map(|(tex, wh, a)| {
            let (lw, lh) = (wh.0 as f32 / s, wh.1 as f32 / s);
            let k = (520.0 / lw).min(140.0 / lh);
            (tex, lw * k, lh * k, a)
        });
        // The words stand on the focused row (or on the carousel's buttons, when the focus is on them), built upwards.
        let actions = HERO_H - 100.0;
        let bottom = if on_feat { actions - 26.0 } else { HERO_H - 40.0 };
        let desc_h = hero.desc.len() as f32 * 22.0 * 1.45;
        let title_h = logo.map_or(hero.title.len() as f32 * theme::DISPLAY * 1.08, |(_, _, h, _)| h);
        let mut y = bottom - desc_h - 46.0 - title_h;
        if let Some((tex, w, h, a)) = logo {
            r.image(tex, CONTENT_X * s, y * s, w * s, h * s, 0.0, [0.0, 0.0, 1.0, 1.0], alpha(WHITE, ta.min(a)));
            y += h;
        } else {
            for line in &hero.title {
                y += theme::DISPLAY * 1.08;
                t.draw(r, SEMIBOLD, px(theme::DISPLAY, s), CONTENT_X * s, y * s, line, alpha(WHITE, ta));
            }
        }
        // One line of facts, then IMDb's mark and rating.
        y += 40.0;
        let mut x = CONTENT_X + t.draw(r, REGULAR, px(21.0, s), CONTENT_X * s, y * s, &hero.facts, alpha(theme::INK2, ta)) / s;
        if !hero.imdb.is_empty() {
            x += if hero.facts.is_empty() { 0.0 } else { 18.0 };
            let bw = t.width(SEMIBOLD, px(15.0, s), "IMDb") / s + 12.0;
            r.rrect(x * s, (y - 17.0) * s, bw * s, 22.0 * s, 4.0 * s, alpha([245, 197, 24, 255], ta));
            t.draw(r, SEMIBOLD, px(15.0, s), (x + 6.0) * s, (y - 1.0) * s, "IMDb", alpha(BLACK, ta));
            t.draw(r, REGULAR, px(21.0, s), (x + bw + 9.0) * s, y * s, &hero.imdb, alpha(theme::INK2, ta));
        }
        y += 6.0;
        for line in &hero.desc {
            y += 22.0 * 1.45;
            t.draw(r, REGULAR, px(22.0, s), CONTENT_X * s, y * s, line, alpha(WHITE, ta * 0.86));
        }
        // The carousel's two actions, only while the focus is on it (Nuvio's hero has none).
        if !on_feat {
            return;
        }
        let y = actions;
        let spot = |n: u64| Some(crate::point::id(pointer::HERO, n));
        let w = theme::button(r, t, s, CONTENT_X, y, "Details", true, feat.button == Some(0), spot(0));
        let list = if feat.listed { "In My List" } else { "Add to My List" };
        let w2 = theme::button(r, t, s, CONTENT_X + w + 16.0, y, list, false, feat.button == Some(1), spot(1));
        let dots_x = CONTENT_X + w + 16.0 + w2 + 36.0;
        if feat.items.len() > 1 {
            for i in 0..feat.items.len() {
                let on = i == feat.ix;
                let dx = dots_x + i as f32 * 22.0;
                r.rrect(dx * s, (y + 24.0) * s, if on { 18.0 } else { 8.0 } * s, 8.0 * s, 4.0 * s, if on { theme::accent() } else { [255, 255, 255, 90] });
            }
        }
    }
}

/// The hero's line in Nuvio's voice from an item's facts ("MOVIE · ACTION · 1H 40M · 2026" → "Movie • Action • 1h 40m • 2026").
pub(super) fn meta_line(facts: &str) -> String {
    let word = |w: &str| {
        let low = w.to_lowercase();
        // A length reads "1h 40m"; a short name stays as written ("TV", "4K"); other words take a capital.
        let runtime = low.ends_with(['h', 'm']) && low[..low.len() - 1].bytes().all(|b| b.is_ascii_digit()) || low.ends_with("min");
        if runtime {
            return low;
        }
        if w.len() <= 3 || w.starts_with(|c: char| c.is_ascii_digit()) {
            return w.to_string();
        }
        let mut c = low.chars();
        c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
    };
    facts.split(" \u{b7} ").map(|p| p.split(' ').map(word).collect::<Vec<_>>().join(" ")).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("  \u{2022}  ")
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_hero_line_reads_as_nuvio_writes_it() {
        assert_eq!(super::meta_line("MOVIE \u{b7} ACTION \u{b7} 1H 40M \u{b7} 2026"), "Movie  \u{2022}  Action  \u{2022}  1h 40m  \u{2022}  2026");
        assert_eq!(super::meta_line("TV \u{b7} SCI-FI \u{b7} 45MIN"), "TV  \u{2022}  Sci-fi  \u{2022}  45min");
        assert_eq!(super::meta_line(""), "");
    }
}

