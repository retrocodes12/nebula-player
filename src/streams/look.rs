//! How the streams page looks, the og's way on a TV (`#view-streams` with release
//! cards): the title's backdrop across the top 400 px with what is playing over it
//! (season and episode, its name, the show, how many streams); the add-ons as chips
//! when two or more answered; then a card per stream: its title and what the release
//! is, its size and seeds, its quality plate and badge pictures, who has it in pills
//! and a play disc, and the file's name at its foot. A row that opens a page is a
//! plain link row.
use super::{plain, Focus, Row, Streams, BACK, BACKDROP, CARD, CHIP, GAP, HEAD, HERO_H, LIST_W, LIST_X};
use crate::addon::Stream;
use crate::release;
use crate::render::{alpha, Renderer, BLACK, WHITE};
use crate::text::{Text, BOLD, MEDIUM, MONO, REGULAR, SEMIBOLD};
use crate::theme::{self, INK, INK2, INK3};
use crate::ui::{px, Services};

/// The add-on's own words for a row, without what the row already shows: its resolution and marks, the
/// add-on's name, and bare punctuation ("[RD+] Torrentio 4k" → "[RD+]"; "Comet | 4K" → "").
pub(super) fn own_words(label: &str, addon: &str) -> String {
    // The add-on's whole name goes (the og's `cleanStreamName`): "Fixture" stays for "Fixture Streams". Matched
    // word by word, case aside, so nothing is cut at a place found in another spelling of the text.
    let words: Vec<&str> = label.split_whitespace().collect();
    let name: Vec<&str> = addon.split_whitespace().collect();
    let at = (!name.is_empty() && words.len() >= name.len()).then(|| (0..=words.len() - name.len()).find(|i| words[*i..*i + name.len()].iter().zip(&name).all(|(a, b)| a.to_lowercase() == b.to_lowercase()))).flatten();
    let label = match at {
        Some(i) => words[..i].iter().chain(&words[i + name.len()..]).copied().collect::<Vec<_>>().join(" "),
        None => label.to_string(),
    };
    label.split_whitespace().filter(|w| w.chars().any(|c| c.is_alphanumeric())).collect::<Vec<_>>().join(" ")
}

/// A stream row as a card.
pub(super) fn row_of(stream: Stream, addon: &str) -> Row {
    let rel = release::parse(&stream.name, &stream.title);
    let silent = crate::pick::no_sound(&stream.name, &stream.title, &stream.file);
    let named = plain(&stream.name);
    let page = (!stream.link.is_empty() && stream.url.is_empty()).then(|| (named.clone(), plain(&stream.title)));
    let title = if rel.title.is_empty() { named } else { rel.title.clone() };
    let tags = if rel.tags.is_empty() { String::new() } else { format!("\u{b7} {}", rel.tags.join(" \u{b7} ")) };
    // Who has it (`rc-pill`): the add-on, the add-on's own words for the row, the service inside it.
    let mut pills = vec![addon.to_string()];
    let own = own_words(&plain(&rel.label), addon);
    if !own.is_empty() && own.chars().count() <= 40 && !title.to_lowercase().contains(&own.to_lowercase()) && own != rel.provider {
        pills.push(own);
    }
    let provider = plain(&rel.provider);
    if !provider.is_empty() && provider != addon {
        pills.push(provider);
    }
    let file = if rel.file.contains('.') && !rel.file.contains(' ') { rel.file.clone() } else { String::new() };
    let fx = super::filter::facets(&stream.name, &stream.title, &stream.url, &rel.file, rel.res, &rel.size, &rel.seeds);
    Row { res: rel.res, silent, title, tags, badges: rel.badges, size: rel.size, seeds: rel.seeds, pills, file, page, addon: addon.to_string(), stream, fx }
}

/// A card's height: its padding, the title line (with the size and seeds beside it), the marks, the pills and
/// play, the file's name (`.stream.rc` on a TV: 262 with everything).
pub(super) fn height(row: &Row) -> f32 {
    if row.page.is_some() {
        return 98.0;
    }
    let top = if row.seeds.is_empty() { 30.4 } else { 55.0 };
    let marks = if row.res.is_empty() && row.badges.is_empty() { 0.0 } else { 43.0 };
    let file = if row.file.is_empty() { 0.0 } else { 50.0 };
    24.0 + top + marks + 70.0 + file + 20.0
}

impl Streams {
    pub(super) fn paint(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        let oy = -self.scroll;
        self.paint_hero(r, t, s, sv, oy);
        if self.chips_shown() {
            self.paint_chips(r, t, s, oy);
        }
        self.paint_rows(r, t, s, oy);
        if sv.now < self.notice.1 {
            theme::toast(r, t, s, &self.notice.0);
        }
    }

    fn paint_hero(&mut self, r: &mut Renderer, t: &mut Text, s: f32, sv: &Services, oy: f32) {
        let (ax, aw) = (80.0, 1840.0);
        if let Some((tex, a)) = self.pics.get(BACKDROP, sv.now, sv.frame) {
            let uv = crate::home::cover_uv(16.0 / 9.0, aw, HERO_H, 0.22);
            r.image(tex, ax * s, oy * s, aw * s, HERO_H * s, 0.0, uv, alpha(WHITE, a));
        }
        let k = |a: f32| alpha(BLACK, a);
        let down = [(0.0, 0.55), (0.26, 0.12), (0.62, 0.55), (0.84, 0.88), (1.0, 1.0)];
        for p in down.windows(2) {
            let (y0, y1) = (((oy + HERO_H * p[0].0) * s).round(), ((oy + HERO_H * p[1].0) * s).round());
            r.gradient((ax * s).round(), y0, (aw * s).round(), y1 - y0, [k(p[0].1), k(p[0].1), k(p[1].1), k(p[1].1)]);
        }
        let across = [(0.0, 0.62), (0.55, 0.1), (0.8, 0.0)];
        for p in across.windows(2) {
            let (x0, x1) = (((ax + aw * p[0].0) * s).round(), ((ax + aw * p[1].0) * s).round());
            r.gradient(x0, (oy * s).round(), x1 - x0, (HERO_H * s).round(), [k(p[0].1), k(p[1].1), k(p[1].1), k(p[0].1)]);
        }
        // The round back button (`.topbar .iconbtn`).
        let (bx, by) = (theme::LEFT, 20.0 + oy);
        r.rrect(bx * s, by * s, 50.0 * s, 50.0 * s, 25.0 * s, theme::FILL);
        if self.focus == Focus::Back {
            r.ring((bx - 4.0) * s, (by - 4.0) * s, 58.0 * s, 58.0 * s, 29.0 * s, 4.0 * s, [255, 255, 255, 89]);
        }
        crate::point::spot(bx * s, by * s, 50.0 * s, 50.0 * s, crate::point::id(BACK, 0));
        crate::vicon::draw(r, &crate::vicon::BACK, (bx + 25.0) * s, (by + 25.0) * s, 22.0 * s, WHITE);
        // What is playing (`.sh-info`), standing on the hero's foot: kick, title, sub, count.
        let (kick, title, sub) = self.hero_words();
        let x = theme::LEFT;
        let count = self.count_words();
        let mut y = HERO_H - 18.0 + oy - 18.2 - if sub.is_empty() { 0.0 } else { 29.0 } - 8.0 - 47.84 - if kick.is_empty() { 0.0 } else { 24.2 };
        if !kick.is_empty() {
            t.draw(r, crate::text::KICKER, px(14.0, s), x * s, (y + 14.1) * s, &kick.to_uppercase(), [235, 235, 245, 230]);
            y += 24.2;
        }
        let title = t.ellipsis(BOLD, px(46.0, s), &title, 1700.0 * s, false);
        t.draw(r, BOLD, px(46.0, s), x * s, (y + 42.3) * s, &title, INK);
        y += 47.84;
        if !sub.is_empty() {
            t.draw(r, REGULAR, px(19.0, s), x * s, (y + 4.0 + 19.1) * s, &sub, [235, 235, 245, 184]);
            y += 29.0;
        }
        t.draw(r, MONO, px(14.0, s), x * s, (y + 8.0 + 14.1) * s, &count.to_uppercase(), INK3);
    }

    /// The hero's words: an episode's "Season 1 · Episode 1", its name and the show; a film's year and name.
    fn hero_words(&self) -> (String, String, String) {
        if let Some((tag, name)) = self.episode.split_once(" \u{b7} ") {
            let digits = |s: &str| s.parse::<u32>().ok();
            let kick = tag.strip_prefix('S').and_then(|r| r.split_once('E')).and_then(|(a, b)| Some(format!("Season {} \u{b7} Episode {}", digits(a)?, digits(b)?))).unwrap_or_else(|| tag.to_string());
            return (kick, name.to_string(), self.watch.name.clone());
        }
        let year = self.line.split(['\u{2022}', '\u{b7}']).map(str::trim).find(|p| p.len() == 4 && p.bytes().all(|b| b.is_ascii_digit())).unwrap_or("").to_string();
        (year, self.watch.name.clone(), String::new())
    }

    fn count_words(&self) -> String {
        let n = self.shown().iter().filter(|i| self.rows[**i].page.is_none()).count();
        if n == 0 {
            return if self.done { String::new() } else { "Asking your add-ons\u{2026}".into() };
        }
        format!("{n} stream{}", if n == 1 { "" } else { "s" })
    }

    /// The chips (`#streamFilters`): ask again (an icon), Filters (filled while any is in force), then All and one an
    /// add-on when two or more add-ons sent streams.
    fn paint_chips(&mut self, r: &mut Renderer, t: &mut Text, s: f32, oy: f32) {
        let y = HERO_H + 8.0 + oy;
        let chosen = match &self.only {
            None => 2,
            Some(a) => self.addons.iter().position(|x| x == a).map_or(2, |i| i + 3),
        };
        let focused = match self.focus {
            Focus::Chip(c) => Some(c),
            _ => None,
        };
        // The row slides (`#streamFilters` scrolls) to keep the lit chip inside the page.
        let hidden = self.hidden();
        let mut names = vec![if hidden > 0 { format!("Filters · {hidden} hidden") } else { "Filters".to_string() }];
        if self.addons.len() >= 2 {
            names.push("All".to_string());
            names.extend(self.addons.iter().cloned());
        }
        let widths: Vec<f32> = names.iter().map(|n| theme::chip_w(t, s, n)).collect();
        if let Some(c) = focused.filter(|c| *c > 0) {
            let start = 47.0 + 7.0 + widths[..c - 1].iter().map(|w| w + 7.0).sum::<f32>();
            let end = start + widths[c - 1];
            self.chips_shift = self.chips_shift.min(start).max(end - (LIST_W + 128.0)).max(0.0);
        } else if focused == Some(0) {
            self.chips_shift = 0.0;
        }
        r.clip(Some([(theme::LEFT - 8.0) * s, (y - 8.0) * s, (1920.0 - theme::LEFT) * s, (theme::CHIP_H + 16.0) * s]));
        // Ask again: a round chip with the og's arrow.
        let (cx, cw) = (theme::LEFT - self.chips_shift, 47.0);
        r.ring(cx * s, y * s, cw * s, cw * s, cw / 2.0 * s, (1.0 * s).max(1.0), theme::HAIR);
        if focused == Some(0) {
            r.ring((cx - 3.0) * s, (y - 3.0) * s, (cw + 6.0) * s, (cw + 6.0) * s, (cw / 2.0 + 3.0) * s, 3.0 * s, WHITE);
        }
        crate::vicon::draw(r, &crate::vicon::REFRESH, (cx + cw / 2.0) * s, (y + cw / 2.0) * s, 22.0 * s, if focused == Some(0) { INK } else { INK2 });
        // Pointer spots only for the part of a chip inside the strip (one slid off to the left is not there).
        let spot = |x: f32, w: f32, n: u64| {
            let (l, rt) = (x.max(theme::LEFT - 8.0), (x + w).min(1920.0));
            if rt - l > 8.0 {
                crate::point::spot(l * s, y * s, (rt - l) * s, theme::CHIP_H * s, crate::point::id(CHIP, n));
            }
        };
        spot(cx, cw, 0);
        let mut x = cx + cw + 7.0;
        for (i, n) in names.iter().enumerate() {
            let on = if i == 0 { self.filt.any() } else { chosen == i + 1 };
            let w = theme::chip(r, t, s, x, y, n, on, false, None);
            spot(x, w, i as u64 + 1);
            if focused == Some(i + 1) {
                r.ring((x - 3.0) * s, (y - 3.0) * s, (w + 6.0) * s, (theme::CHIP_H + 6.0) * s, (theme::CHIP_H / 2.0 + 3.0) * s, 3.0 * s, WHITE);
            }
            x += w + 7.0;
        }
        r.clip(None);
    }

    fn paint_rows(&mut self, r: &mut Renderer, t: &mut Text, s: f32, oy: f32) {
        let shown = self.shown();
        let last = shown.first().is_some_and(|i| self.is_last(*i));
        let mut y = self.list_y() + oy;
        for (at, i) in shown.iter().enumerate() {
            if last && at < 2 {
                let head = if at == 0 { "Last played" } else { "Others" };
                t.draw(r, SEMIBOLD, px(26.0, s), LIST_X * s, (y + 4.0 + 26.1) * s, head, INK);
                y += HEAD;
            }
            let row = &self.rows[*i];
            let h = height(row);
            let top = y;
            y += h + GAP;
            if top > 1080.0 || top + h < 0.0 {
                continue;
            }
            let lit = self.focus == Focus::Card(at);
            crate::point::spot(LIST_X * s, top * s, LIST_W * s, h * s, crate::point::id(CARD, at as u64));
            // The card (`.stream.rc`): grey, a faint edge; lit, lighter grey in a white ring.
            r.rrect(LIST_X * s, top * s, LIST_W * s, h * s, 16.0 * s, if lit { theme::L2 } else { theme::L1 });
            if lit {
                r.ring((LIST_X - 3.0) * s, (top - 3.0) * s, (LIST_W + 6.0) * s, (h + 6.0) * s, 19.0 * s, 3.0 * s, WHITE);
            }
            let (x0, right) = (LIST_X + 26.0, LIST_X + LIST_W - 28.0);
            if let Some((name, words)) = &row.page {
                // A link row (`.slink`): its name, its words, the open-outside mark.
                t.draw(r, SEMIBOLD, px(21.0, s), x0 * s, (top + 22.0 + 21.1) * s, name, INK);
                t.draw(r, REGULAR, px(16.0, s), x0 * s, (top + 22.0 + 31.0 + 16.1) * s, words, INK2);
                crate::vicon::draw(r, &crate::vicon::OPEN, (right - 7.0) * s, (top + h / 2.0) * s, 18.0 * s, if lit { INK } else { INK2 });
                continue;
            }
            let x0 = LIST_X + 28.0;
            // Its size and seeds at the right (`.s-spec`).
            let mut room = right - x0;
            if !row.size.is_empty() {
                let w = t.width(MONO, px(19.0, s), &row.size) / s;
                t.draw(r, MONO, px(19.0, s), (right - w) * s, (top + 26.0 + 19.6) * s, &row.size, INK);
                room = room.min(right - w - 16.0 - x0);
            }
            if !row.seeds.is_empty() {
                let words = format!("\u{2191} {} seeds", row.seeds);
                let w = t.width(MONO, px(15.0, s), &words) / s;
                t.draw(r, MONO, px(15.0, s), (right - w) * s, (top + 55.0 + 17.0) * s, &words, INK2);
                room = room.min(right - w - 16.0 - x0);
            }
            // Its title and what the release is (`.rc-head`: 23 px, the title bold).
            let title = t.ellipsis(BOLD, px(23.0, s), &row.title, room * s, false);
            let tw = t.draw(r, BOLD, px(23.0, s), x0 * s, (top + 24.0 + 23.4) * s, &title, INK) / s;
            if !row.tags.is_empty() && tw + 20.0 < room {
                let tags = t.ellipsis(MEDIUM, px(23.0, s), &format!(" {}", row.tags), (room - tw) * s, false);
                t.draw(r, MEDIUM, px(23.0, s), (x0 + tw) * s, (top + 24.0 + 23.4) * s, &tags, INK2);
            }
            let mut y2 = top + 24.0 + if row.seeds.is_empty() { 30.4 } else { 55.0 };
            // The quality plate and the badge pictures (`.rc-marks`).
            if !row.res.is_empty() || !row.badges.is_empty() {
                y2 += 10.0;
                let mut x = x0;
                if !row.res.is_empty() {
                    let w = t.width(MONO, px(17.0, s), row.res) / s + 18.0;
                    r.rrect(x * s, (y2 + 3.0) * s, w * s, 27.0 * s, 7.0 * s, WHITE);
                    t.draw(r, MONO, px(17.0, s), (x + 9.0) * s, (y2 + 3.0 + 19.5) * s, row.res, BLACK);
                    x += w + 12.0;
                }
                for b in &row.badges {
                    x += crate::badges::draw(r, b, x * s, (y2 + 3.5) * s, 26.0 * s) / s + 14.0;
                }
                y2 += 33.0;
            }
            // Who has it, in pills, and the play disc (`.rc-foot`).
            y2 += 10.0;
            let mut x = x0;
            for p in &row.pills {
                let w = t.width(SEMIBOLD, px(17.0, s), p) / s + 36.0;
                if x + w > right - 80.0 {
                    break;
                }
                r.rrect(x * s, (y2 + 9.0) * s, w * s, 40.0 * s, 20.0 * s, theme::FILL);
                t.draw(r, SEMIBOLD, px(17.0, s), (x + 18.0) * s, (y2 + 9.0 + 10.0 + 16.25) * s, p, INK);
                x += w + 10.0;
            }
            let (px0, pd) = (right - 60.0, 60.0);
            r.rrect(px0 * s, y2 * s, pd * s, pd * s, pd / 2.0 * s, if lit { theme::accent() } else { WHITE });
            crate::vicon::draw(r, &crate::vicon::PLAY, (px0 + pd / 2.0 + 1.0) * s, (y2 + pd / 2.0) * s, 24.0 * s, if lit { WHITE } else { BLACK });
            y2 += 60.0;
            // The file's name at the foot (`.rc-file`), over a hairline.
            if !row.file.is_empty() {
                y2 += 14.0;
                r.fill(x0 * s, y2 * s, (right - x0) * s, (1.0 * s).max(1.0), theme::HAIR);
                let file = t.ellipsis(MONO, px(15.5, s), &row.file, (right - x0) * s, false);
                t.draw(r, MONO, px(15.5, s), x0 * s, (y2 + 12.0 + 17.5) * s, &file, INK3);
            }
            if row.silent {
                let words = "No sound on this TV";
                let w = t.width(MONO, px(13.0, s), words) / s;
                t.draw(r, MONO, px(13.0, s), (right - 80.0 - w) * s, (top + h - 92.0) * s, words, INK3);
            }
        }
        if shown.is_empty() {
            let words = if self.done { "No streams found" } else { "Asking your add-ons\u{2026}" };
            t.draw(r, REGULAR, px(19.0, s), LIST_X * s, (self.list_y() + oy + 40.0) * s, words, INK2);
        }
    }
}
