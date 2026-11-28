//! The launch card, as the web player shows it while it picks the best stream
//! by itself (Settings › Streams › Play the best stream by itself): the title's
//! backdrop, its name, what is happening ("Asking Torrentio for streams…",
//! "Found 12 streams · still asking 2 add-ons", "Playing 1080p · Torrentio"), a
//! running bar, one chip per add-on asked with what it found, and how to choose
//! yourself. Any press or a move of the pointer hides it and the list is the viewer's.
use super::{Streams, BACKDROP};
use crate::render::{alpha, Renderer, BLACK, WHITE};
use crate::text::{Text, MEDIUM, SEMIBOLD};
use crate::theme;
use crate::ui::{px, Services};

/// The address of a stream that turned out to be a stand-in clip (a debrid service still fetching the file),
/// told by the player as it leaves; the list it came back to takes it up.
/// With the title it was for: only that title's list takes it (the list under a next episode is the episode before's).
static BRIEF: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);

pub fn note_brief(url: &str, title_id: &str) {
    *BRIEF.lock().unwrap_or_else(|e| e.into_inner()) = Some((url.to_string(), title_id.to_string()));
}

/// The stand-in stream of title `id`, if one was told (one for another title is let go).
pub(super) fn take_brief(id: &str) -> Option<String> {
    BRIEF.lock().unwrap_or_else(|e| e.into_inner()).take().and_then(|(url, of)| (of == id).then_some(url))
}

/// How long the card says what it chose before the player opens.
pub(super) const SAY_CHOSEN: f32 = 0.8;
/// The beat between every add-on having answered and the pick. None: it was the web player's 0.7 s, a wait with
/// nothing left to wait for (the pick is made from what is in), and playback is what the viewer is waiting for.
pub(super) const AFTER_ALL: f32 = 0.0;

impl Streams {
    /// The card is up: the pick is coming and the viewer has not taken over.
    pub(super) fn launching(&self, sv: &Services) -> bool {
        !self.auto_mode(sv).is_empty() && !self.touched && (!self.picked || self.chosen.is_some()) && self.link.is_none()
    }

    /// What the card says now.
    fn launch_line(&self) -> String {
        if let Some((i, _)) = self.chosen {
            let row = &self.rows[i];
            let line = [String::from("Playing"), row.res.to_string(), row.addon.clone()].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" \u{b7} ").replacen(" \u{b7} ", " ", 1);
            return if self.retry { format!("That one wasn\u{2019}t ready \u{b7} {line}") } else { line };
        }
        let found: usize = self.asked.iter().filter_map(|a| a.1).sum();
        let still: Vec<&str> = self.asked.iter().filter(|a| a.1.is_none()).map(|a| a.0.as_str()).collect();
        let who = match still.as_slice() {
            [one] => one.to_string(),
            [a, b] => format!("{a} and {b}"),
            more => format!("{} add-ons", more.len()),
        };
        match (found, still.is_empty()) {
            (0, true) => "Finding the best stream\u{2026}".to_string(),
            (0, false) => format!("Asking {who} for streams\u{2026}"),
            (n, false) => format!("Found {n} stream{} \u{b7} still asking {who}", if n > 1 { "s" } else { "" }),
            (n, true) => format!("Found {n} stream{} \u{b7} picking the best", if n > 1 { "s" } else { "" }),
        }
    }

    pub(super) fn paint_launch(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        if !self.launching(sv) {
            return;
        }
        let s = sv.s;
        crate::point::cover_all(1920.0 * s, 1080.0 * s);
        // Nothing is under the card (the list is not painted while it shows) but the frame's own black.
        if let Some((tex, a)) = self.pics.get(BACKDROP, sv.now, sv.frame) {
            r.image(tex, 0.0, 0.0, 1920.0 * s, 1080.0 * s, 0.0, [0.0, 0.0, 1.0, 1.0], alpha(WHITE, a));
        }
        // The words stand bottom-left on a shade that leaves the picture its top and right.
        r.gradient(0.0, 0.0, 1920.0 * s, 1080.0 * s, [[0, 0, 0, 60], [0, 0, 0, 40], [0, 0, 0, 215], [0, 0, 0, 245]]);
        r.gradient(0.0, 0.0, 1200.0 * s, 1080.0 * s, [[0, 0, 0, 120], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 170]]);
        let x = 80.0;
        let chosen = self.chosen.is_some();
        // From the bottom up: the hint, the chips, the bar, the line, the name.
        let hint = "Press any button to choose a stream yourself";
        t.draw(r, MEDIUM, px(20.0, s), x * s, 1000.0 * s, hint, theme::INK3);
        let mut cx = x;
        for (name, got) in &self.asked {
            let label = match got {
                Some(n) if *n > 0 => format!("{name}  {n}"),
                Some(_) => format!("{name}  none"),
                None => name.clone(),
            };
            let w = t.width(MEDIUM, px(19.0, s), &label) / s + 52.0;
            if cx + w > 1840.0 {
                break;
            }
            r.rrect(cx * s, 924.0 * s, w * s, 42.0 * s, 21.0 * s, [255, 255, 255, if got.is_some() { 30 } else { 18 }]);
            let dot = match got {
                Some(n) if *n > 0 => theme::accent(),
                Some(_) => [255, 255, 255, 70],
                None => [255, 255, 255, (110.0 + 90.0 * (sv.now * 4.0).sin()) as u8],
            };
            r.rrect((cx + 18.0) * s, 940.0 * s, 10.0 * s, 10.0 * s, 5.0 * s, dot);
            t.draw(r, MEDIUM, px(19.0, s), (cx + 38.0) * s, 952.0 * s, &label, if matches!(got, Some(0)) { theme::INK3 } else { WHITE });
            cx += w + 12.0;
        }
        // A running bar while it looks; full once it has chosen.
        let (bw, by) = (670.0, 892.0);
        r.rrect(x * s, by * s, bw * s, 5.0 * s, 2.5 * s, [255, 255, 255, 36]);
        if chosen {
            r.rrect(x * s, by * s, bw * s, 5.0 * s, 2.5 * s, theme::accent());
        } else {
            let run = (sv.now * 0.7).fract();
            let (from, to) = ((run * 1.4 - 0.4).max(0.0), (run * 1.4).min(1.0));
            r.rrect((x + bw * from) * s, by * s, (bw * (to - from)).max(4.0) * s, 5.0 * s, 2.5 * s, WHITE);
        }
        let line = self.launch_line();
        if chosen {
            r.rrect((x + 2.0) * s, 834.0 * s, 32.0 * s, 32.0 * s, 16.0 * s, theme::accent());
            crate::vicon::draw(r, &crate::vicon::CHECK, (x + 18.0) * s, 850.0 * s, 22.0 * s, BLACK);
        } else {
            crate::glyph::spinner(r, (x + 18.0) * s, 850.0 * s, 15.0 * s, 3.4 * s, sv.now * 6.0, WHITE);
        }
        t.draw(r, MEDIUM, px(32.0, s), (x + 54.0) * s, 862.0 * s, &line, WHITE);
        let title = t.wrap(SEMIBOLD, px(78.0, s), &self.watch.name, 1300.0 * s, 2);
        let mut y = 800.0 - (title.len() as f32 - 1.0) * 84.0;
        for l in &title {
            t.draw(r, SEMIBOLD, px(78.0, s), x * s, y * s, l, WHITE);
            y += 84.0;
        }
        if !self.episode.is_empty() {
            let top = 800.0 - (title.len() as f32 - 1.0) * 84.0 - 92.0;
            t.draw(r, MEDIUM, px(24.0, s), x * s, top * s, &self.episode, theme::INK2);
        }
    }
}
