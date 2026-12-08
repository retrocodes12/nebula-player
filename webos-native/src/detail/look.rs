//! How a title's page looks, the og's way on a TV (`#view-detail`): the backdrop held
//! behind the whole page, darkening as the page scrolls; the round back button; from a
//! third of the way down the logo (or the name), the kicker with the rating, the story,
//! the buttons, the facts, the stars, the genres, the cast in circles and the credits;
//! for a show its seasons as chips over the episode rows.
use super::{pointer, season_name, trailer, Btn, Detail, Ys, Zone, BACKDROP, EP_H, LOGO, THUMB};
use crate::addon::Episode;
use crate::render::{alpha, Color, Renderer, BLACK, WHITE};
use crate::text::{Text, BOLD, KICKER, MEDIUM, MONO, MONO_WIDE, REGULAR, SEMIBOLD};
use crate::theme::{self, INK, INK2, INK3, LEFT};
use crate::ui::{px, Services};

const ART_X: f32 = 80.0;
/// `html.tv .det-body { padding-top: 30vh }` under the 84 px top bar.
const BODY_Y: f32 = 408.0;
const DESC_W: f32 = 728.0;
const GREEN: Color = [48, 209, 88, 255];

/// "2022-06-23" → "Jun 23, 2022" (the og's episode dates); anything else as it is.
pub fn date_words(d: &str) -> String {
    const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let p: Vec<&str> = d.split('-').collect();
    match (p.first().and_then(|y| y.parse::<u32>().ok()), p.get(1).and_then(|m| m.parse::<usize>().ok()), p.get(2).and_then(|x| x.parse::<u32>().ok())) {
        (Some(y), Some(m @ 1..=12), Some(day)) => format!("{} {day}, {y}", M[m - 1]),
        _ => d.to_string(),
    }
}

fn bands(r: &mut Renderer, s: f32, x: f32, y: f32, w: f32, h: f32, stops: &[(f32, f32)], across: bool) {
    let k = |a: f32| alpha(BLACK, a);
    for p in stops.windows(2) {
        if across {
            let (x0, x1) = (((x + w * p[0].0) * s).round(), ((x + w * p[1].0) * s).round());
            r.gradient(x0, (y * s).round(), x1 - x0, (h * s).round(), [k(p[0].1), k(p[1].1), k(p[1].1), k(p[0].1)]);
        } else {
            let (y0, y1) = (((y + h * p[0].0) * s).round(), ((y + h * p[1].0) * s).round());
            r.gradient((x * s).round(), y0, (w * s).round(), y1 - y0, [k(p[0].1), k(p[0].1), k(p[1].1), k(p[1].1)]);
        }
    }
}

impl Detail {
    pub(super) fn paint(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let (s, oy) = (sv.s, -self.scroll);
        if !self.laid_out {
            self.laid_out = true;
            self.title = t.wrap(BOLD, px(58.0, s), &self.item.name, 840.0 * s, 2);
            self.about = t.wrap(REGULAR, px(19.0, s), &self.item.description, DESC_W * s, 6);
        }
        // The backdrop stays put behind the page (`html.tv.lite .det-back`: fixed), cut to fill it 15 % down.
        let (aw, ah) = (1920.0 - ART_X, 1080.0);
        if let Some((tex, a)) = self.pics.get(BACKDROP, sv.now, sv.frame) {
            let uv = crate::home::cover_uv(16.0 / 9.0, aw, ah, 0.15);
            r.image(tex, ART_X * s, 0.0, aw * s, ah * s, 0.0, uv, alpha(WHITE, a));
        }
        bands(r, s, ART_X, 0.0, aw, ah, &[(0.0, 1.0), (0.26, 0.66), (0.52, 0.22), (0.74, 0.0)], true);
        // `.det-dim`, the backdrop stepping back as the page scrolls, is folded into the downward fade (black over
        // black at `dim`, then at `a`, is black at a + dim·(1 − a)): one layer the size of the screen less to paint.
        let dim = (self.scroll / 560.0).min(0.78);
        let with_dim = |a: f32| a + dim * (1.0 - a);
        bands(r, s, ART_X, 0.0, aw, ah, &[(0.0, with_dim(0.24)), (0.28, with_dim(0.04)), (0.62, with_dim(0.58)), (1.0, with_dim(0.86))], false);
        // The round back button (`.topbar .iconbtn`).
        let (bx, by) = (LEFT, 26.0 + oy);
        r.rrect(bx * s, by * s, 50.0 * s, 50.0 * s, 25.0 * s, theme::FILL);
        if self.zone == super::Zone::Back {
            r.ring((bx - 4.0) * s, (by - 4.0) * s, 58.0 * s, 58.0 * s, 29.0 * s, 4.0 * s, [255, 255, 255, 89]);
        }
        pointer::spot(s, bx, by, 50.0, 50.0, pointer::BACK, 0);
        crate::vicon::draw(r, &crate::vicon::BACK, (bx + 25.0) * s, (by + 25.0) * s, 22.0 * s, WHITE);
        let mut ys = Ys::default();
        let y = self.paint_words(r, t, sv, oy, &mut ys);
        let y = self.paint_more(r, t, s, oy, y, &mut ys);
        self.paint_episodes(r, t, sv, oy, y, &mut ys);
        self.ys = ys;
        if let Some(sh) = &self.trailer {
            crate::point::cover_all(1920.0 * s, 1080.0 * s);
            trailer::draw(r, t, s, sh);
        }
    }

    /// The logo or name, the kicker, the story and the buttons. Returns where the buttons end (page units).
    fn paint_words(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services, oy: f32, ys: &mut Ys) -> f32 {
        let s = sv.s;
        let mut y = BODY_Y;
        // Asked only once its address is known (an empty one marks the slot failed for good).
        if !self.item.logo.is_empty() {
            self.pics.want_logo(LOGO, &self.item.logo, (520.0 * s) as u32, (180.0 * s) as u32);
        }
        match (self.pics.get(LOGO, sv.now, sv.frame), self.pics.size(LOGO)) {
            (Some((tex, a)), Some((w, h))) => {
                let (lw, lh) = (w as f32 / s, h as f32 / s);
                let k = (520.0 / lw).min(180.0 / lh).min(1.0);
                r.image(tex, LEFT * s, (y + oy) * s, lw * k * s, lh * k * s, 0.0, [0.0, 0.0, 1.0, 1.0], alpha(WHITE, a));
                y += lh * k + 16.0;
            }
            _ => {
                for line in &self.title {
                    t.draw(r, BOLD, px(58.0, s), LEFT * s, (y + oy + 50.75) * s, line, INK);
                    y += 60.32;
                }
                y += 12.0;
            }
        }
        // The kicker: the years and seasons (or the years alone), its age mark and IMDb rating in little frames.
        y += 2.0;
        let meta = self.meta.as_ref();
        let years = meta.map_or(self.item.year.clone(), |m| if m.years.is_empty() { self.item.year.clone() } else { m.years.clone() });
        let seasons = self.seasons.iter().filter(|n| **n != 0).count();
        let mut kick = vec![years];
        if seasons > 0 {
            kick.push(format!("{seasons} Season{}", if seasons == 1 { "" } else { "s" }));
        }
        let kick = kick.into_iter().filter(|k| !k.is_empty()).collect::<Vec<_>>().join(" \u{b7} ").to_uppercase();
        let mut x = LEFT + t.draw(r, KICKER, px(15.0, s), LEFT * s, (y + oy + 18.9) * s, &kick, [235, 235, 245, 209]) / s;
        if !self.item.rating.is_empty() {
            let words = format!("\u{2605} {}", self.item.rating);
            x += if kick.is_empty() { 0.0 } else { 14.0 };
            let w = t.width(MONO, px(15.0, s), &words) / s + 22.0;
            r.ring(x * s, (y + oy) * s, w * s, 27.0 * s, 6.0 * s, (1.0 * s).max(1.0), [255, 255, 255, 77]);
            t.draw(r, MONO, px(15.0, s), (x + 11.0) * s, (y + oy + 19.0) * s, &words, INK);
        }
        y += 27.0 + 14.0;
        for line in &self.about {
            t.draw(r, REGULAR, px(19.0, s), LEFT * s, (y + oy + 21.95) * s, line, [235, 235, 245, 204]);
            y += 30.4;
        }
        y += 16.0;
        ys.buttons = y;
        let mut x = LEFT;
        for (i, b) in self.buttons().iter().enumerate() {
            let lit = self.zone == Zone::Buttons(i);
            let spot = Some(crate::point::id(pointer::BUTTON, i as u64));
            let w = match b {
                Btn::Play => {
                    let w = theme::button_w(t, s, &self.next.1) + 25.0;
                    r.rrect(x * s, (y + oy) * s, w * s, theme::CONTROL_H * s, theme::CONTROL_H / 2.0 * s, WHITE);
                    if lit {
                        theme::pill_focus(r, s, x, y + oy, w, theme::CONTROL_H, true);
                    }
                    crate::vicon::draw(r, &crate::vicon::PLAY, (x + 38.5) * s, (y + oy + 25.5) * s, 17.0 * s, BLACK);
                    t.draw(r, SEMIBOLD, px(18.0, s), (x + 55.0) * s, (y + oy + 14.0 + 18.1) * s, &self.next.1, BLACK);
                    crate::point::spot(x * s, (y + oy) * s, w * s, theme::CONTROL_H * s, spot.unwrap_or(0));
                    w
                }
                Btn::Surprise => theme::button(r, t, s, x, y + oy - 1.0, "Surprise me", false, lit, spot),
                Btn::Trailer => theme::button(r, t, s, x, y + oy - 1.0, "Trailer", false, lit, spot),
                Btn::List => theme::button(r, t, s, x, y + oy - 1.0, if self.listed { "\u{2713} In My List" } else { "+ My List" }, false, lit, spot),
                Btn::Recommend => theme::button(r, t, s, x, y + oy - 1.0, "Recommend", false, lit, spot),
            };
            x += w + 10.0;
        }
        y + 61.0
    }

    /// The facts, the stars, the genres, the cast and the credits. Returns where they end.
    fn paint_more(&mut self, r: &mut Renderer, t: &mut Text, s: f32, oy: f32, y: f32, ys: &mut Ys) -> f32 {
        let mut y = y;
        let Some(m) = self.meta.as_ref() else { return y };
        // The facts (`.det-facts`): the status in a frame, the length, the country, hairlines between.
        let parts: Vec<(&str, bool)> = [(m.status.as_str(), true), (m.runtime.as_str(), false), (m.country.as_str(), false)].into_iter().filter(|(p, _)| !p.is_empty()).collect();
        if !parts.is_empty() {
            y += 22.0;
            let mut x = LEFT;
            for (i, (p, framed)) in parts.iter().enumerate() {
                if i > 0 {
                    r.fill((x + 18.0) * s, (y + oy + 5.5) * s, 1.0 * s, 18.7 * s, [255, 255, 255, 71]);
                    x += 37.0;
                }
                if *framed {
                    let up = p.to_uppercase();
                    let w = t.width(MONO_WIDE, px(14.0, s), &up) / s + 26.0;
                    r.ring(x * s, (y + oy) * s, w * s, 30.0 * s, 6.0 * s, (1.0 * s).max(1.0), [255, 255, 255, 77]);
                    t.draw(r, MONO_WIDE, px(14.0, s), (x + 13.0) * s, (y + oy + 6.0 + 14.1) * s, &up, INK);
                    x += w;
                } else {
                    x += t.draw(r, REGULAR, px(17.0, s), x * s, (y + oy + 4.0 + 17.1) * s, p, INK2) / s;
                }
            }
            y += 30.0;
        }
        // The stars (`.det-rate`), in a pill with "RATE IT".
        y += 18.0;
        ys.stars = y;
        let given = crate::ratings::of(&self.item.kind, &self.item.id) as usize;
        let lbl = t.width(MONO_WIDE, px(14.0, s), "RATE IT") / s;
        let pill_w = 9.0 + 5.0 * 44.0 + 12.0 + lbl + 23.0;
        r.ring(LEFT * s, (y + oy) * s, pill_w * s, 58.0 * s, 29.0 * s, (1.0 * s).max(1.0), theme::HAIR);
        for i in 0..5 {
            let (sx, sy) = (LEFT + 9.0 + i as f32 * 44.0, y + 7.0);
            let lit = self.zone == Zone::Stars(i);
            if lit {
                r.rrect(sx * s, (sy + oy) * s, 44.0 * s, 44.0 * s, 22.0 * s, WHITE);
            }
            let c = if lit { BLACK } else if i < given { theme::accent() } else { INK3 };
            crate::vicon::draw(r, &crate::vicon::STAR, (sx + 22.0) * s, (sy + oy + 22.0) * s, 30.0 * s, c);
            pointer::spot(s, sx, sy + oy, 44.0, 44.0, pointer::STAR, i);
        }
        t.draw(r, MONO_WIDE, px(14.0, s), (LEFT + 9.0 + 220.0 + 12.0) * s, (y + oy + 20.0 + 14.1) * s, "RATE IT", INK3);
        y += 58.0;
        // The genres as chips (`.det-chips span`).
        if !m.genres.is_empty() {
            y += 6.0;
            let mut x = LEFT;
            for g in m.genres.iter().take(6) {
                let w = t.width(MEDIUM, px(16.0, s), g) / s + 38.0;
                r.ring(x * s, (y + oy) * s, w * s, 41.0 * s, 20.5 * s, (1.0 * s).max(1.0), [255, 255, 255, 56]);
                t.draw(r, MEDIUM, px(16.0, s), (x + 19.0) * s, (y + oy + 10.0 + 16.1) * s, g, INK);
                x += w + 8.0;
            }
            y += 49.0;
        }
        // The cast: CAST, then a circle and a name each (`html.tv .det-chips.cast .cast-p`).
        let cast = self.cast();
        if !cast.is_empty() {
            y += 14.0;
            t.draw(r, MONO_WIDE, px(14.0, s), LEFT * s, (y + oy + 14.1) * s, "CAST", INK3);
            y += 18.0 + 8.0 + 6.0;
            ys.cast = y;
            for (i, name) in cast.iter().enumerate() {
                let x = LEFT + i as f32 * 168.0;
                if x > 1900.0 {
                    break;
                }
                let lit = self.zone == Zone::Cast(i);
                let (ax, ay) = (x + 19.0, y + oy);
                r.rrect(ax * s, ay * s, 112.0 * s, 112.0 * s, 56.0 * s, theme::L2);
                if lit {
                    r.ring(ax * s, ay * s, 112.0 * s, 112.0 * s, 56.0 * s, 4.0 * s, WHITE);
                }
                let l: String = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_default();
                let lw = t.width(BOLD, px(42.0, s), &l) / s;
                t.draw(r, BOLD, px(42.0, s), (ax + 56.0 - lw / 2.0) * s, (ay + 56.0 + 15.0) * s, &l, WHITE);
                for (li, line) in t.wrap(REGULAR, px(20.0, s), name, 150.0 * s, 2).iter().enumerate() {
                    let w = t.width(REGULAR, px(20.0, s), line) / s;
                    t.draw(r, REGULAR, px(20.0, s), (x + 75.0 - w / 2.0) * s, (ay + 124.0 + 3.0 + 20.1 + li as f32 * 26.0) * s, line, if lit { INK } else { INK2 });
                }
                pointer::spot(s, x, ay, 150.0, 176.0, pointer::CAST, i);
            }
            y += 176.0 + 14.0;
        }
        // The credits (`.det-credits`): who wrote it, who directed it.
        let rows: Vec<(&str, String)> = [("DIRECTOR", m.directors.iter().take(3).cloned().collect::<Vec<_>>().join(", ")), ("WRITER", m.writers.iter().take(3).cloned().collect::<Vec<_>>().join(", "))].into_iter().filter(|(_, v)| !v.is_empty()).collect();
        if !rows.is_empty() {
            y += 18.0;
            for (i, (label, names)) in rows.iter().enumerate() {
                let ly = y + i as f32 * 33.0 + oy;
                t.draw(r, MONO_WIDE, px(14.0, s), LEFT * s, (ly + 3.0 + 14.1) * s, label, INK3);
                t.draw(r, REGULAR, px(17.0, s), (LEFT + 130.0) * s, (ly + 5.0 + 17.1) * s, names, INK2);
            }
            y += rows.len() as f32 * 33.0 - 6.0;
        }
        y
    }

    fn paint_episodes(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services, oy: f32, y: f32, ys: &mut Ys) {
        let s = sv.s;
        let mut y = y;
        let shown: Vec<(usize, Episode)> = self.shown().into_iter().map(|(i, e)| (i, e.clone())).collect();
        if self.item.kind == "series" && self.waiting {
            t.draw(r, REGULAR, px(19.0, s), LEFT * s, (y + oy + 60.0) * s, "Loading episodes\u{2026}", INK2);
        }
        // The seasons as chips (`.det-seasons`), the chosen one filled.
        if self.seasons.len() > 1 {
            y += 28.0;
            ys.seasons = y;
            let names: Vec<String> = self.seasons.iter().map(|n| season_name(*n)).collect();
            let focused = (self.zone == Zone::Seasons).then_some(self.season);
            theme::tabs(r, t, s, LEFT, y + oy, &names, self.season, focused, &|i| crate::point::id(pointer::SEASON, i as u64));
            y += 47.0 + 10.0;
        }
        y += 10.0;
        ys.list = y;
        let next = self.next.0;
        let (tw, th) = (224.0, 126.0);
        let row_w = 1560.0;
        for (row, (ix, e)) in shown.iter().enumerate() {
            let ey = y + oy + row as f32 * EP_H;
            if ey > 1080.0 || ey + EP_H < 0.0 {
                continue;
            }
            let lit = self.zone == Zone::Episodes && row == self.episode;
            pointer::spot(s, LEFT, ey, row_w, EP_H, pointer::EPISODE, row);
            if row > 0 && !lit {
                r.fill(LEFT * s, ey * s, row_w * s, (1.0 * s).max(1.0), theme::HAIR);
            }
            if lit {
                r.rrect(LEFT * s, ey * s, row_w * s, EP_H * s, 12.0 * s, theme::L2);
                r.ring((LEFT - 3.0) * s, (ey - 3.0) * s, (row_w + 6.0) * s, (EP_H + 6.0) * s, 15.0 * s, 3.0 * s, WHITE);
            } else if next == Some(*ix) {
                r.ring(LEFT * s, ey * s, row_w * s, EP_H * s, 12.0 * s, (1.0 * s).max(1.0), [255, 255, 255, 102]);
            }
            let (px0, py0) = (LEFT + 14.0, ey + 18.0);
            let key = THUMB + *ix as u64;
            self.pics.want(key, &e.thumbnail, (tw * s) as u32, (th * s) as u32);
            r.rrect(px0 * s, py0 * s, tw * s, th * s, 8.0 * s, theme::L1);
            if let Some((tex, a)) = self.pics.get(key, sv.now, sv.frame) {
                r.image(tex, px0 * s, py0 * s, tw * s, th * s, 8.0 * s, [0.0, 0.0, 1.0, 1.0], alpha(WHITE, a));
            }
            let rec = sv.progress.lock().map(|d| d[crate::progress::key(&self.item.kind, &e.id)].clone()).unwrap_or_default();
            if rec["done"].as_bool() == Some(true) {
                r.rrect((px0 + tw - 34.0) * s, (py0 + 6.0) * s, 28.0 * s, 28.0 * s, 14.0 * s, [0, 0, 0, 168]);
                crate::vicon::draw(r, &crate::vicon::CHECK, (px0 + tw - 20.0) * s, (py0 + 20.0) * s, 16.0 * s, GREEN);
            } else if crate::progress::resumable(&rec) {
                let part = (rec["pos"].as_f64().unwrap_or(0.0) / rec["dur"].as_f64().unwrap_or(1.0)).clamp(0.0, 1.0) as f32;
                let (bx, by, bw) = (px0 + 6.0, py0 + th - 10.0, tw - 12.0);
                r.rrect(bx * s, by * s, bw * s, 4.0 * s, 2.0 * s, [255, 255, 255, 66]);
                r.rrect(bx * s, by * s, (bw * part).max(4.0) * s, 4.0 * s, 2.0 * s, WHITE);
            }
            // Its words, centred on the picture: EPISODE N · DATE, the name, two lines of story.
            let tx = px0 + tw + 14.0;
            let lines = self.overviews.entry(*ix).or_insert_with(|| t.wrap(REGULAR, px(16.0, s), &e.overview, (row_w - tw - 56.0) * s, 2)).clone();
            let block = 18.0 + 4.0 + 27.0 + if lines.is_empty() { 0.0 } else { 4.0 + lines.len() as f32 * 23.2 };
            let mut wy = ey + (EP_H - block) / 2.0;
            let kick = [format!("Episode {}", e.number), date_words(&e.released)].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" \u{b7} ").to_uppercase();
            t.draw(r, MONO_WIDE, px(14.0, s), tx * s, (wy + 14.1) * s, &kick, INK3);
            wy += 22.0;
            t.draw(r, SEMIBOLD, px(21.0, s), tx * s, (wy + 3.0 + 21.1) * s, &e.title, INK);
            if next == Some(*ix) {
                let w = t.width(SEMIBOLD, px(14.0, s), "Up next") / s + 28.0;
                let ux = LEFT + row_w - 14.0 - w;
                r.rrect(ux * s, wy * s, w * s, 32.0 * s, 16.0 * s, [118, 118, 128, 102]);
                t.draw(r, SEMIBOLD, px(14.0, s), (ux + 14.0) * s, (wy + 7.0 + 14.1) * s, "Up next", WHITE);
            }
            wy += 27.0 + 4.0;
            for line in &lines {
                t.draw(r, REGULAR, px(16.0, s), tx * s, (wy + 2.7 + 16.1) * s, line, INK2);
                wy += 23.2;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn episode_dates_read_as_the_og_writes_them() {
        assert_eq!(super::date_words("2022-06-23"), "Jun 23, 2022");
        assert_eq!(super::date_words("soon"), "soon");
    }
}
