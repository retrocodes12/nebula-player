//! How a title's page looks: its backdrop over the whole screen, the words in
//! the lower left (an eyebrow, the name, one facts line, the story, the actions,
//! the cast as words), and for a show its seasons as tabs over the episodes,
//! further down the page.
use super::{facts, pointer, season_name, trailer, Detail, Zone, BACKDROP, EP_H, LIST_Y, SEASONS_Y, THUMB};
use crate::addon::Episode;
use crate::render::{Renderer, BLACK, WHITE};
use crate::text::{Text, MEDIUM, REGULAR, SEMIBOLD};
use crate::theme::{self, BODY, DISPLAY, INK, INK2, INK3, LEFT, SMALL};
use crate::ui::{px, Services};

/// Where the actions and the cast sit (1080p units, before the page scrolls).
const ACTIONS_Y: f32 = 806.0;
const CAST_Y: f32 = 930.0;
const TEXT_W: f32 = 980.0;

impl Detail {
    pub(super) fn paint(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let (s, oy) = (sv.s, -self.scroll);
        if !self.laid_out {
            self.laid_out = true;
            self.title = t.wrap(SEMIBOLD, px(DISPLAY, s), &self.item.name, TEXT_W * s, 2);
            self.about = t.wrap(REGULAR, px(BODY, s), &self.item.description, 900.0 * s, 3);
        }
        // The backdrop fills the screen; the words' side and the foot dissolve into black.
        if let Some((tex, a)) = self.pics.get(BACKDROP, sv.now, sv.frame) {
            r.image(tex, 0.0, oy * s, 1920.0 * s, 1080.0 * s, 0.0, [0.0, 0.0, 1.0, 1.0], [255, 255, 255, (a * 255.0) as u8]);
        }
        let (clear, veil) = ([0, 0, 0, 0], [0, 0, 0, 235]);
        r.gradient(0.0, oy * s, 1300.0 * s, 1080.0 * s, [veil, clear, clear, veil]);
        r.gradient(0.0, (oy + 560.0) * s, 1920.0 * s, 521.0 * s, [clear, clear, BLACK, BLACK]);
        // The way back, for a pointer (Back on the remote does the same).
        r.rrect(56.0 * s, (oy + 44.0) * s, 56.0 * s, 56.0 * s, 28.0 * s, [30, 30, 34, 220]);
        pointer::spot(s, 56.0, oy + 44.0, 56.0, 56.0, pointer::BACK, 0);
        crate::vicon::draw(r, &crate::vicon::BACK, 82.0 * s, (oy + 72.0) * s, 24.0 * s, WHITE);
        self.paint_words(r, t, s, oy);
        self.paint_actions(r, t, s, oy);
        self.paint_cast(r, t, s, oy);
        self.paint_episodes(r, t, sv, oy);
        if let Some(sh) = &self.trailer {
            crate::point::cover_all(1920.0 * s, 1080.0 * s);
            trailer::draw(r, t, s, sh);
        }
    }

    fn paint_words(&mut self, r: &mut Renderer, t: &mut Text, s: f32, oy: f32) {
        // The kind as a viewer says it; an add-on's own kind (a sport, a channel) as it names it.
        let kind = match self.item.kind.as_str() {
            "series" => "Series".to_string(),
            "movie" => "Film".to_string(),
            "tv" | "channel" => "Live TV".to_string(),
            other => other.chars().next().map_or(String::new(), |c| c.to_uppercase().chain(other.chars().skip(1)).collect()),
        };
        let kind = kind.as_str();
        let genres: Vec<&str> = self.meta.as_ref().map(|m| m.genres.iter().take(3).map(String::as_str).collect()).unwrap_or_default();
        let mut eyebrow = vec![kind];
        eyebrow.extend(genres);
        // Upwards from the story, so a long name never runs into it.
        let about_y = ACTIONS_Y - 34.0 - self.about.len() as f32 * BODY * 1.45;
        let facts_y = about_y - 22.0;
        let title_end = facts_y - 46.0;
        let title_top = title_end - (self.title.len().max(1) - 1) as f32 * DISPLAY * 1.05;
        // Over a picture the eyebrow is white (the accent would sink into it); an accent bar marks it.
        let ey = oy + title_top - DISPLAY - 8.0;
        r.rrect(LEFT * s, (ey - 13.0) * s, 4.0 * s, 16.0 * s, 2.0 * s, theme::accent());
        theme::draw_facts(r, t, s, LEFT + 14.0, ey, &theme::facts(&eyebrow), INK);
        for (i, line) in self.title.iter().enumerate() {
            t.draw(r, SEMIBOLD, px(DISPLAY, s), LEFT * s, (oy + title_top + i as f32 * DISPLAY * 1.05) * s, line, INK);
        }
        let seasons = self.seasons.iter().filter(|n| **n != 0).count();
        let runtime = self.meta.as_ref().map(|m| m.runtime.as_str()).unwrap_or("");
        let rating = if self.item.rating.is_empty() { String::new() } else { format!("IMDb {}", self.item.rating) };
        theme::draw_facts(r, t, s, LEFT, oy + facts_y, &theme::facts(&[&facts(&self.item, runtime, seasons), &rating]), INK2);
        for (i, line) in self.about.iter().enumerate() {
            t.draw(r, REGULAR, px(BODY, s), LEFT * s, (oy + about_y + 26.0 + i as f32 * BODY * 1.45) * s, line, INK2);
        }
    }

    fn paint_actions(&mut self, r: &mut Renderer, t: &mut Text, s: f32, oy: f32) {
        let y = oy + ACTIONS_Y;
        let mut x = LEFT;
        x += theme::button(r, t, s, x, y, &self.next.1, true, self.zone == Zone::Buttons(0), Some(crate::point::id(pointer::BUTTON, 0))) + 16.0;
        let (lit, spot) = (self.zone == Zone::Buttons(1), Some(crate::point::id(pointer::BUTTON, 1)));
        x += if self.listed { theme::button_marked(r, t, s, x, y, "In My List", lit, spot) } else { theme::button(r, t, s, x, y, "Add to My List", false, lit, spot) } + 16.0;
        if self.trailer_id().is_some() {
            theme::button(r, t, s, x, y, "Trailer", false, self.zone == Zone::Buttons(2), Some(crate::point::id(pointer::BUTTON, 2)));
        }
    }

    fn paint_cast(&mut self, r: &mut Renderer, t: &mut Text, s: f32, oy: f32) {
        let Some(m) = &self.meta else { return };
        if m.cast.is_empty() {
            return;
        }
        theme::draw_facts(r, t, s, LEFT, oy + CAST_Y, "STARRING", INK3);
        let mut x = LEFT - 14.0;
        for (i, name) in m.cast.iter().take(5).enumerate() {
            let w = t.width(MEDIUM, px(SMALL, s), name) / s + 28.0;
            let lit = self.zone == Zone::Cast(i);
            let y = oy + CAST_Y + 14.0;
            if lit {
                r.rrect(x * s, y * s, w * s, 44.0 * s, theme::R * s, WHITE);
            }
            t.draw(r, MEDIUM, px(SMALL, s), (x + 14.0) * s, (y + 29.0) * s, name, if lit { BLACK } else { INK2 });
            pointer::spot(s, x, y, w, 44.0, pointer::CAST, i);
            x += w + 4.0;
        }
    }

    fn paint_episodes(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services, oy: f32) {
        let s = sv.s;
        let shown: Vec<(usize, Episode)> = self.shown().into_iter().map(|(i, e)| (i, e.clone())).collect();
        if self.item.kind == "series" && self.waiting {
            t.draw(r, REGULAR, px(BODY, s), LEFT * s, (oy + SEASONS_Y + 36.0) * s, "Loading episodes\u{2026}", INK2);
        }
        if self.seasons.len() > 1 {
            let names: Vec<String> = self.seasons.iter().map(|n| season_name(*n)).collect();
            let focused = (self.zone == Zone::Seasons).then_some(self.season);
            theme::tabs(r, t, s, LEFT - 18.0, oy + SEASONS_Y, &names, self.season, focused, &|i| crate::point::id(pointer::SEASON, i as u64));
        }
        let (tw, th) = (256.0, 144.0);
        for (row, (ix, e)) in shown.iter().enumerate() {
            let ey = oy + LIST_Y + row as f32 * EP_H;
            if ey > 1080.0 || ey + EP_H < 0.0 {
                continue;
            }
            let lit = self.zone == Zone::Episodes && row == self.episode;
            pointer::spot(s, LEFT, ey, 1920.0 - LEFT - 96.0, EP_H - 12.0, pointer::EPISODE, row);
            let key = THUMB + *ix as u64;
            self.pics.want(key, &e.thumbnail, (tw * s) as u32, (th * s) as u32);
            r.rrect(LEFT * s, ey * s, tw * s, th * s, theme::R * s, theme::LIFT);
            if let Some((tex, a)) = self.pics.get(key, sv.now, sv.frame) {
                r.image(tex, LEFT * s, ey * s, tw * s, th * s, theme::R * s, [0.0, 0.0, 1.0, 1.0], [255, 255, 255, (a * 255.0) as u8]);
            }
            if lit {
                theme::picture_ring(r, s, LEFT, ey, tw, th);
            }
            // Watched: an accent dot in the corner. Part way: an accent bar along the picture's foot.
            let rec = sv.progress.lock().map(|d| d[crate::progress::key(&self.item.kind, &e.id)].clone()).unwrap_or_default();
            if rec["done"].as_bool() == Some(true) {
                r.rrect((LEFT + tw - 40.0) * s, (ey + 12.0) * s, 28.0 * s, 28.0 * s, 14.0 * s, [0, 0, 0, 170]);
                crate::vicon::draw(r, &crate::vicon::CHECK, (LEFT + tw - 26.0) * s, (ey + 26.0) * s, 18.0 * s, theme::accent());
            } else if crate::progress::resumable(&rec) {
                let part = (rec["pos"].as_f64().unwrap_or(0.0) / rec["dur"].as_f64().unwrap_or(1.0)).clamp(0.0, 1.0) as f32;
                r.rrect((LEFT + 12.0) * s, (ey + th - 16.0) * s, (tw - 24.0) * s, 5.0 * s, 2.5 * s, [255, 255, 255, 70]);
                r.rrect((LEFT + 12.0) * s, (ey + th - 16.0) * s, ((tw - 24.0) * part).max(5.0) * s, 5.0 * s, 2.5 * s, theme::accent());
            }
            let tx = LEFT + tw + 36.0;
            theme::draw_facts(r, t, s, tx, ey + 26.0, &theme::facts(&[&format!("episode {}", e.number), &e.released]), if lit { theme::accent() } else { INK3 });
            t.draw(r, MEDIUM, px(BODY, s), tx * s, (ey + 62.0) * s, &e.title, if lit { INK } else { INK2 });
            let lines = self.overviews.entry(*ix).or_insert_with(|| t.wrap(REGULAR, px(SMALL, s), &e.overview, (1920.0 - tx - 160.0) * s, 2));
            for (li, line) in lines.iter().enumerate() {
                t.draw(r, REGULAR, px(SMALL, s), tx * s, (ey + 96.0 + 28.0 * li as f32) * s, line, INK3);
            }
        }
    }
}
