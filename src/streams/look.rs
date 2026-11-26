//! How the streams page looks: the title on the left over its backdrop, with the
//! focused stream's full release name under it; on the right the add-ons as tabs
//! over a dense list, one row per stream: its resolution, what the release is,
//! its facts line, its size. About eight rows show at once.
use super::{plain, Focus, Row, Streams, BACKDROP, LIST_END, LIST_W, LIST_X, LIST_Y, PITCH, ROW_H, TABS_Y, CARD, CHIP};
use crate::addon::Stream;
use crate::release;
use crate::render::Renderer;
use crate::text::{Text, MEDIUM, REGULAR, SEMIBOLD};
use crate::theme::{self, BODY, FACTS, HEAD, INK, INK2, INK3, SMALL, TITLE};
use crate::ui::{px, Services};

/// The add-on's own words for a row, without what the row already shows: its resolution and marks, the
/// add-on's name, and bare punctuation ("[RD+] Torrentio 4k" → "[RD+]"; "Comet | 4K" → "").
pub(super) fn own_words(label: &str, addon: &str) -> String {
    let named: Vec<String> = addon.to_lowercase().split_whitespace().map(str::to_string).collect();
    label.split_whitespace().filter(|w| w.chars().any(|c| c.is_alphanumeric()) && !named.contains(&w.to_lowercase())).collect::<Vec<_>>().join(" ")
}

/// Where a release line names its source ("⚙️ TorrentGalaxy").
fn source_of(title: &str) -> String {
    title.split("\u{2699}").nth(1).map(|rest| rest.trim_start_matches('\u{fe0f}').split_whitespace().take(2).collect::<Vec<_>>().join(" ")).unwrap_or_default()
}

/// A file name read aloud: dots and underscores between words become spaces, a dot inside a number stays ("7.1").
pub(super) fn spaced(name: &str) -> String {
    let c: Vec<char> = name.chars().collect();
    (0..c.len()).map(|i| {
        let digits = i > 0 && i + 1 < c.len() && c[i - 1].is_ascii_digit() && c[i + 1].is_ascii_digit();
        if (c[i] == '.' && !digits) || c[i] == '_' { ' ' } else { c[i] }
    }).collect()
}

/// A stream row as the list shows it.
pub(super) fn row_of(stream: Stream, addon: &str) -> Row {
    let rel = release::parse(&stream.name, &stream.title);
    let silent = crate::pick::no_sound(&stream.name, &stream.title, &stream.file);
    let named = plain(&stream.name);
    let (head, facts) = if stream.url.is_empty() && stream.link.is_empty() {
        (named, theme::facts(&[stream.note]))
    } else {
        let head = if rel.tags.is_empty() { named } else { rel.tags.join("  ") };
        let seeds = if rel.seeds.is_empty() { String::new() } else { format!("{} seeds", rel.seeds) };
        // The add-on's own marks first (a cached or debrid marker), then what the release is.
        let own = if rel.tags.is_empty() { String::new() } else { own_words(&plain(&rel.label), addon) };
        let source = plain(&source_of(&stream.title));
        let mut parts: Vec<&str> = vec![&own];
        parts.extend(rel.marks.iter().copied());
        parts.push(&seeds);
        parts.push(&source);
        if !stream.link.is_empty() {
            parts.push("opens on your phone");
        }
        (head, theme::facts(&parts))
    };
    let full = if rel.file.is_empty() { plain(&stream.title) } else { rel.file.clone() };
    Row { res: rel.res, silent, head, facts, size: rel.size, full, addon: addon.to_string(), stream }
}

impl Streams {
    pub(super) fn paint(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        if let Some((tex, a)) = self.pics.get(BACKDROP, sv.now, sv.frame) {
            r.image(tex, 0.0, 0.0, 1920.0 * s, 1080.0 * s, 0.0, [0.0, 0.0, 1.0, 1.0], [255, 255, 255, (a * 200.0) as u8]);
        }
        // Darker under the list than under the title.
        r.gradient(0.0, 0.0, 1920.0 * s, 1080.0 * s, [[0, 0, 0, 120], [0, 0, 0, 225], [0, 0, 0, 225], [0, 0, 0, 120]]);
        r.gradient(0.0, 0.0, 760.0 * s, 1080.0 * s, [[0, 0, 0, 60], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 160]]);
        self.paint_title(r, t, s);
        self.paint_tabs(r, t, s);
        self.paint_rows(r, t, s);
        if sv.now < self.notice.1 {
            theme::toast(r, t, s, &self.notice.0);
        }
    }

    fn paint_title(&mut self, r: &mut Renderer, t: &mut Text, s: f32) {
        let x = theme::LEFT;
        let eyebrow = if self.episode.is_empty() { "Streams".to_string() } else { self.episode.clone() };
        let eyebrow = t.ellipsis(crate::text::MONO, px(FACTS, s), &eyebrow.to_uppercase(), 540.0 * s, false);
        r.rrect(x * s, (theme::EYEBROW_Y - 13.0) * s, 4.0 * s, 16.0 * s, 2.0 * s, theme::accent());
        t.draw(r, crate::text::MONO, px(FACTS, s), (x + 14.0) * s, theme::EYEBROW_Y * s, &eyebrow, INK);
        if self.title.is_empty() {
            self.title = t.wrap(SEMIBOLD, px(TITLE, s), &self.watch.name, 560.0 * s, 3);
        }
        let mut y = theme::TITLE_Y;
        for line in &self.title {
            t.draw(r, SEMIBOLD, px(TITLE, s), x * s, y * s, line, INK);
            y += TITLE * 1.15;
        }
        theme::draw_facts(r, t, s, x, y + 6.0, &theme::facts(&self.line.split(['•', '·']).collect::<Vec<_>>()), INK2);
        let shown = self.shown();
        let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let count = if shown.is_empty() { String::new() } else { theme::facts(&[&plural(shown.len(), "stream", "streams"), &plural(self.addons.len(), "add-on", "add-ons")]) };
        theme::draw_facts(r, t, s, x, y + 40.0, &count, INK3);
        // The focused stream in full: what the row could only shorten.
        let Focus::Card(at) = self.focus else { return };
        let Some(row) = shown.get(at).map(|i| &self.rows[*i]) else { return };
        let top = 640.0;
        theme::hairline(r, s, x, top, 560.0);
        theme::draw_facts(r, t, s, x, top + 40.0, &theme::facts(&[&format!("from {}", row.addon)]), INK);
        let mut y = top + 84.0;
        for line in t.wrap(REGULAR, px(SMALL, s), &spaced(&row.full), 560.0 * s, 5) {
            t.draw(r, REGULAR, px(SMALL, s), x * s, y * s, &line, INK2);
            y += SMALL * 1.5;
        }
        let mut notes: Vec<&str> = Vec::new();
        if self.last.as_ref().is_some_and(|sig| row.addon == sig.addon && crate::play::matches(&row.stream, sig)) {
            notes.push("the one you chose last time");
        }
        if row.silent {
            notes.push("no sound on this TV (DTS)");
        }
        theme::draw_facts(r, t, s, x, y + 16.0, &theme::facts(&notes), INK3);
    }

    fn paint_tabs(&mut self, r: &mut Renderer, t: &mut Text, s: f32) {
        let mut names: Vec<String> = vec![if self.done { "Refresh".to_string() } else { "Asking\u{2026}".to_string() }, "All".to_string()];
        names.extend(self.addons.iter().cloned());
        let widths: Vec<f32> = names.iter().map(|n| t.width(MEDIUM, px(BODY, s), n) / s + 36.0 + theme::STEP).collect();
        if let Focus::Chip(c) = self.focus {
            // Keep the focused tab inside the list's width.
            let (start, end) = (widths[..c].iter().sum::<f32>(), widths[..=c].iter().sum::<f32>());
            self.chip_scroll = self.chip_scroll.min(start).max(end - LIST_W);
        } else {
            self.chip_scroll = 0.0;
        }
        let chosen = match &self.only {
            None => 1,
            Some(a) => self.addons.iter().position(|x| x == a).map_or(1, |i| i + 2),
        };
        let focused = match self.focus {
            Focus::Chip(c) => Some(c),
            Focus::Card(_) => None,
        };
        r.clip(Some([LIST_X * s, (TABS_Y - 10.0) * s, LIST_W * s, 90.0 * s]));
        theme::tabs(r, t, s, LIST_X - self.chip_scroll, TABS_Y, &names, chosen, focused, &|i| crate::point::id(CHIP, i as u64));
        r.clip(None);
    }

    fn paint_rows(&mut self, r: &mut Renderer, t: &mut Text, s: f32) {
        let shown = self.shown();
        r.clip(Some([(LIST_X - 8.0) * s, (LIST_Y - 8.0) * s, (LIST_W + 16.0) * s, (LIST_END - LIST_Y + 8.0) * s]));
        for (at, i) in shown.iter().enumerate() {
            let y = LIST_Y + at as f32 * PITCH - self.scroll;
            if y + ROW_H < LIST_Y - 8.0 || y > LIST_END {
                continue;
            }
            let row = &self.rows[*i];
            let lit = self.focus == Focus::Card(at);
            let dead = row.stream.url.is_empty() && row.stream.link.is_empty();
            let (ink, ink2) = theme::row(r, s, LIST_X, y, LIST_W, ROW_H, lit);
            let (ink, ink2) = if dead && !lit { (INK3, INK3) } else { (ink, ink2) };
            let (top, bottom) = (y.max(LIST_Y - 8.0), (y + ROW_H).min(LIST_END));
            crate::point::spot(LIST_X * s, top * s, LIST_W * s, (bottom - top) * s, crate::point::id(CARD, at as u64));
            // The release chosen last time: an accent dot before it.
            if self.last.as_ref().is_some_and(|sig| row.addon == sig.addon && !dead && crate::play::matches(&row.stream, sig)) {
                theme::chosen_dot_on(r, s, LIST_X + 14.0, y + ROW_H / 2.0, lit);
            }
            let res = if row.res.is_empty() { "\u{2014}" } else { row.res };
            t.draw(r, SEMIBOLD, px(HEAD, s), (LIST_X + 30.0) * s, (y + 57.0) * s, res, ink);
            let cx = LIST_X + 170.0;
            let room = LIST_W - 170.0 - 230.0;
            let head = t.ellipsis(MEDIUM, px(BODY, s), &row.head, room * s, false);
            t.draw(r, MEDIUM, px(BODY, s), cx * s, (y + 40.0) * s, &head, ink);
            let mut facts = row.facts.clone();
            if row.silent && !dead {
                facts = theme::facts(&["no sound here", &facts]);
            }
            let facts = t.ellipsis(crate::text::MONO, px(FACTS, s), &facts, room * s, false);
            theme::draw_facts(r, t, s, cx, y + 72.0, &facts, ink2);
            let right = LIST_X + LIST_W - 28.0;
            if !row.size.is_empty() {
                let w = t.width(MEDIUM, px(BODY, s), &row.size) / s;
                t.draw(r, MEDIUM, px(BODY, s), (right - w) * s, (y + 40.0) * s, &row.size, ink);
            }
            // Which add-on, only where the list mixes them.
            if self.only.is_none() {
                let name = t.ellipsis(crate::text::MONO, px(FACTS, s), &row.addon.to_uppercase(), 200.0 * s, false);
                let w = t.width(crate::text::MONO, px(FACTS, s), &name) / s;
                theme::draw_facts(r, t, s, right - w, y + 72.0, &name, ink2);
            }
        }
        if shown.is_empty() {
            let words = if self.done { "No streams found" } else { "Asking your add-ons\u{2026}" };
            t.draw(r, REGULAR, px(BODY, s), (LIST_X + 30.0) * s, (LIST_Y + 56.0) * s, words, INK2);
        }
        r.clip(None);
    }
}
