//! What the player draws over the picture: subtitles, the controls in the web
//! player's layout, the board while paused, the next episode's card.
use super::next::Up;
use super::{clock, pointer, rate_name, Focus, PlayerScreen, Tool, SLEEPS};
use crate::{glyph, vicon};
use crate::prefs;
use crate::render::{Color, Renderer, BLACK, WHITE};
use crate::subs::{self, Style};
use crate::text::{Text, MEDIUM, MONO, REGULAR, SEMIBOLD};
use crate::ui::{px, wall_clock, Services, INK_DIM, INK_FAINT};

/// The web player's glass on a TV (no blur there either): its round buttons, and its toolbar with a hairline edge.
const GLASS: Color = [80, 80, 88, 107];
const BAR: Color = [44, 44, 46, 199];
const EDGE: Color = [255, 255, 255, 26];
/// The lit item of the toolbar: a white pill with dark words, as on the web player, tvOS and Nuvio.
const LIT: Color = [255, 255, 255, 235];

/// A round glass button; focused, a soft white ring outside it (the web player's focus).
fn circle(r: &mut Renderer, cx: f32, cy: f32, d: f32, s: f32, focused: bool) {
    r.rrect((cx - d / 2.0) * s, (cy - d / 2.0) * s, d * s, d * s, d / 2.0 * s, GLASS);
    if focused {
        r.ring((cx - d / 2.0 - 4.0) * s, (cy - d / 2.0 - 4.0) * s, (d + 8.0) * s, (d + 8.0) * s, (d / 2.0 + 4.0) * s, 4.0 * s, [255, 255, 255, 128]);
    }
}

/// A pill of text with a coloured dot before it, centred on `cx`.
fn notice(r: &mut Renderer, t: &mut Text, s: f32, cx: f32, y: f32, text: &str, dot: Color) {
    let w = t.width(MEDIUM, px(18.0, s), text) / s + 74.0;
    let x = cx - w / 2.0;
    r.rrect(x * s, y * s, w * s, 52.0 * s, 26.0 * s, [28, 28, 30, 240]);
    r.rrect((x + 22.0) * s, (y + 21.0) * s, 10.0 * s, 10.0 * s, 5.0 * s, dot);
    t.draw(r, MEDIUM, px(18.0, s), (x + 46.0) * s, (y + 33.0) * s, text, WHITE);
}

impl PlayerScreen {
    /// Subtitle lines in the chosen look, centred on `at.0` with their last line resting on `at.1`.
    pub(super) fn paint_lines(&self, r: &mut Renderer, t: &mut Text, sv: &Services, lines: &[&str], at: (f32, f32), style: &Style) {
        let s = sv.s;
        let size = px(40.0 * subs::SIZES[style.size].2, s);
        let font = if style.bold { SEMIBOLD } else { MEDIUM };
        let wrapped: Vec<String> = lines.iter().flat_map(|l| t.wrap(font, size, l, 1500.0 * s, 3)).collect();
        let pitch = size as f32 * 1.34;
        let ink = subs::COLORS[style.color].2;
        for (i, line) in wrapped.iter().enumerate() {
            let w = t.width(font, size, line);
            let (x, base) = (at.0 * s - w / 2.0, at.1 * s - (wrapped.len() - 1 - i) as f32 * pitch);
            let plate = subs::BGS[style.bg].2;
            if plate > 0 {
                r.rrect(x - size as f32 * 0.3, base - size as f32 * 0.98, w + size as f32 * 0.6, pitch, size as f32 * 0.12, [0, 0, 0, plate]);
            }
            let o = (size as f32 * 0.055).max(1.0);
            match style.edge {
                0 => {
                    t.draw(r, font, size, x + o, base + o * 1.3, line, [0, 0, 0, 235]);
                }
                1 => {
                    for (dx, dy) in [(-o, -o), (o, -o), (-o, o), (o, o), (0.0, -o), (0.0, o), (-o, 0.0), (o, 0.0)] {
                        t.draw(r, font, size, x + dx, base + dy, line, BLACK);
                    }
                }
                _ => {}
            }
            t.draw(r, font, size, x, base, line, ink);
        }
    }

    pub(super) fn paint(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        if self.rescuing(sv.now) {
            notice(r, t, s, 960.0, 60.0, self.rescue_words(), [150, 150, 156, 255]);
            if self.failed.is_some() || self.player.is_err() {
                return;
            }
        }
        if self.failed.is_some() || self.player.is_err() {
            return self.paint_failure(r, t, sv);
        }
        if self.panel.is_some() {
            return self.paint_panel(r, t, sv);
        }
        // The picture itself: a click there pauses or plays on.
        pointer::spot(s, 0.0, 0.0, 1920.0, 1080.0, pointer::VIDEO, 0);
        let now_ms = self.live_ms(sv.now);
        let shown_ms = self.scrub.map_or(now_ms, |(to, _)| to);
        let waiting = !self.started || self.buffering;
        let controls = self.controls_shown(sv.now);

        // Picture subtitles, where the file places them on the picture.
        if let (Some(p), false) = (&self.own.pictures, self.paused) {
            p.draw(r, 1920.0 * s, 1080.0 * s);
        }
        // Subtitles sit above the controls while those show.
        let style = sv.sub_style.lock().map(|d| Style::from(&d)).unwrap_or_default();
        let lines: Vec<String> = subs::at(&self.subs.cues, now_ms - self.subs.offset).iter().map(|l| l.to_string()).collect();
        if !lines.is_empty() && !self.paused {
            let rest = if controls { 770.0 } else { 1008.0 };
            let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
            self.paint_lines(r, t, sv, &refs, (960.0, (rest - subs::POSITIONS[style.pos].2).min(rest)), &style);
        }
        if sv.now < self.subs.note.1 && !controls {
            notice(r, t, s, 960.0, 60.0, &self.subs.note.0, [255, 96, 80, 255]);
        }
        if self.stand_in() {
            notice(r, t, s, 960.0, 60.0, "This source sent a short message instead of the film. Back: try another stream.", [255, 96, 80, 255]);
        }
        let skip = self.skip_offer(sv);
        if controls {
            self.paint_controls(r, t, sv, shown_ms, waiting);
        }
        if let Some((label, _)) = skip.filter(|_| self.offered.is_none()) {
            // A white pill bottom right: OK skips.
            let w = t.width(SEMIBOLD, px(20.0, s), label) / s + 64.0;
            let (x, y) = (1864.0 - w, if controls { 770.0 } else { 940.0 });
            r.rrect(x * s, y * s, w * s, 60.0 * s, 30.0 * s, WHITE);
            pointer::spot(s, x, y, w, 60.0, pointer::SKIP, 0);
            t.draw(r, SEMIBOLD, px(20.0, s), (x + 32.0) * s, (y + 38.0) * s, label, BLACK);
        }
        self.paint_up_next(r, t, sv, controls);
        if self.info {
            self.paint_info(r, t, sv);
        }
    }

    fn paint_controls(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services, shown_ms: i64, waiting: bool) {
        let s = sv.s;
        let (clear, shade) = ([0, 0, 0, 0], [0, 0, 0, 205]);
        r.gradient(0.0, 0.0, 1920.0 * s, 300.0 * s, [shade, shade, clear, clear]);
        r.gradient(0.0, 700.0 * s, 1920.0 * s, 380.0 * s, [clear, clear, shade, shade]);

        // Top: the way back; the time, when this ends, and what this stream is.
        circle(r, 73.0, 63.0, 58.0, s, self.focus == Focus::Top(0));
        pointer::round(s, 73.0, 63.0, 58.0, pointer::TOP, 0);
        vicon::draw(r, &vicon::BACK, 73.0 * s, 63.0 * s, 26.0 * s, WHITE);
        circle(r, 1847.0, 63.0, 58.0, s, self.focus == Focus::Top(1));
        pointer::round(s, 1847.0, 63.0, 58.0, pointer::TOP, 1);
        vicon::draw(r, &vicon::INFO, 1847.0 * s, 63.0 * s, 26.0 * s, WHITE);
        let left_ms = self.dur_ms.map(|d| ((d - shown_ms).max(0) as f64 / self.rate()) as i64);
        if prefs::clock(&sv.prefs) {
            let top = match left_ms {
                Some(left) => format!("{} · Ends {}", wall_clock(0), wall_clock(left / 1000)),
                None => wall_clock(0),
            };
            let tw = t.width(MONO, px(16.0, s), &top);
            t.draw(r, MONO, px(16.0, s), 1800.0 * s - tw, 69.0 * s, &top, [255, 255, 255, 220]);
        }

        // Middle: back a step, play or pause, on a step.
        let step = prefs::seek_step(&sv.prefs).to_string();
        // The web player's TV sizes: 72 px jumps with the step under their arrow, a 96 px play button.
        for (x, forward) in [(836.0, false), (1084.0, true)] {
            circle(r, x, 540.0, 72.0, s, false);
            pointer::round(s, x, 540.0, 72.0, pointer::JUMP, forward as usize);
            vicon::draw(r, if forward { &vicon::FORWARD } else { &vicon::REWIND }, x * s, 532.0 * s, 28.0 * s, WHITE);
            let w = t.width(SEMIBOLD, px(12.0, s), &step);
            t.draw(r, SEMIBOLD, px(12.0, s), x * s - w / 2.0, 562.0 * s, &step, WHITE);
        }
        // The play button wears the web player's lit glass: the remote's OK always acts on it.
        r.rrect(912.0 * s, 492.0 * s, 96.0 * s, 96.0 * s, 48.0 * s, [110, 110, 120, 140]);
        pointer::round(s, 960.0, 540.0, 96.0, pointer::PLAY, 0);
        if waiting {
            glyph::spinner(r, 960.0 * s, 540.0 * s, 20.0 * s, 3.2 * s, sv.now * 5.0, WHITE);
        } else if self.paused {
            vicon::draw(r, &vicon::PLAY, 963.0 * s, 540.0 * s, 42.0 * s, WHITE);
        } else {
            vicon::draw(r, &vicon::PAUSE, 960.0 * s, 540.0 * s, 40.0 * s, WHITE);
        }
        if !self.started {
            notice(r, t, s, 960.0, 800.0, "Opening the stream…", [150, 150, 156, 255]);
        }

        let sub = self.play.line();
        if self.paused && prefs::pause_board(&sv.prefs) {
            // The board: what is on, how much is left.
            t.draw(r, MONO, px(13.0, s), 56.0 * s, 150.0 * s, "PAUSED", INK_FAINT);
            t.draw(r, SEMIBOLD, px(56.0, s), 56.0 * s, 218.0 * s, &self.play.title, WHITE);
            t.draw(r, REGULAR, px(22.0, s), 56.0 * s, 264.0 * s, &sub, INK_DIM);
            if let Some(left) = left_ms {
                let mut x = 56.0;
                for chip in [format!("{} min left", (left + 59_000) / 60_000), format!("Ends {}", wall_clock(left / 1000))] {
                    let w = t.width(REGULAR, px(16.0, s), &chip) / s + 32.0;
                    r.rrect(x * s, 348.0 * s, w * s, 40.0 * s, 20.0 * s, GLASS);
                    t.draw(r, REGULAR, px(16.0, s), (x + 16.0) * s, 374.0 * s, &chip, [255, 255, 255, 220]);
                    x += w + 12.0;
                }
            }
        } else {
            t.draw(r, SEMIBOLD, px(30.0, s), 56.0 * s, 820.0 * s, &self.play.title, WHITE);
            let sub = t.ellipsis(REGULAR, px(18.0, s), &sub, 1300.0 * s, false);
            t.draw(r, REGULAR, px(18.0, s), 56.0 * s, 872.0 * s, &sub, INK_DIM);
        }

        // The scrubber, with where we are and how much is left at its ends.
        let (x0, x1, y) = (56.0, 1864.0, 907.0);
        r.rrect(x0 * s, y * s, (x1 - x0) * s, 10.0 * s, 5.0 * s, [72, 72, 76, 235]);
        pointer::spot(s, x0, y - 22.0, x1 - x0, 54.0, pointer::SCRUB, 0);
        let part = self.dur_ms.filter(|d| *d > 0).map_or(0.0, |d| (shown_ms as f32 / d as f32).clamp(0.0, 1.0));
        // What is already held ahead of the playhead, a shade lighter than the rest.
        if let (Some(ahead), Some(dur)) = (self.ahead_ms(), self.dur_ms.filter(|d| *d > 0)) {
            let reach = ((shown_ms + ahead) as f32 / dur as f32).clamp(part, 1.0);
            r.rrect((x0 + (x1 - x0) * part - 5.0).max(x0) * s, y * s, ((x1 - x0) * (reach - part) + 5.0) * s, 10.0 * s, 5.0 * s, [128, 128, 134, 235]);
        }
        r.rrect(x0 * s, y * s, ((x1 - x0) * part).max(10.0) * s, 10.0 * s, 5.0 * s, [200, 200, 205, 255]);
        // The file's chapters: a gap in the bar where each begins.
        if let Some(dur) = self.dur_ms.filter(|d| *d > 0 && !self.live) {
            for (at, _) in self.chapters() {
                let f = (*at * 1000.0) as f32 / dur as f32;
                if f > 0.004 && f < 0.996 {
                    r.fill((x0 + (x1 - x0) * f - 1.5) * s, y * s, 3.0 * s, 10.0 * s, [0, 0, 0, 255]);
                }
            }
        }
        let pill = |r: &mut Renderer, t: &mut Text, text: &str, right: bool| {
            let w = t.width(MONO, px(15.0, s), text) / s + 30.0;
            let x = if right { x1 - w } else { x0 };
            r.rrect(x * s, 938.0 * s, w * s, 34.0 * s, 17.0 * s, [28, 28, 30, 235]);
            t.draw(r, MONO, px(15.0, s), (x + 15.0) * s, 960.0 * s, text, WHITE);
        };
        if self.live {
            // Live: no times, a red mark.
            r.rrect(x0 * s, 938.0 * s, 78.0 * s, 34.0 * s, 17.0 * s, [229, 9, 20, 255]);
            t.draw(r, MONO, px(15.0, s), (x0 + 18.0) * s, 960.0 * s, "LIVE", WHITE);
        } else {
            pill(r, t, &clock(shown_ms), false);
        }
        if let Some(dur) = self.dur_ms.filter(|_| !self.live) {
            let right = if prefs::time_total(&sv.prefs) { clock(dur) } else { format!("\u{2212}{}", clock(dur - shown_ms)) };
            pill(r, t, &right, true);
        }
        if self.scrub.is_some() {
            // Seekr's picture of that moment above it (the nearest one made, dimmed, while it is cut).
            if let Some((tex, (tw, th), own)) = self.own.seekr.as_mut().and_then(|k| k.picture(shown_ms, sv.now)) {
                let (cw, ch) = (320.0, 320.0 * th as f32 / tw.max(1) as f32);
                let cx = (x0 + (x1 - x0) * part - cw / 2.0).clamp(x0, x1 - cw);
                r.rrect((cx - 3.0) * s, (836.0 - ch - 3.0) * s, (cw + 6.0) * s, (ch + 6.0) * s, 13.0 * s, WHITE);
                r.image(tex, cx * s, (836.0 - ch) * s, cw * s, ch * s, 10.0 * s, [0.0, 0.0, 1.0, 1.0], if own { WHITE } else { [150, 150, 150, 255] });
            }
            // Where the presses lead, over the bar.
            let label = clock(shown_ms);
            let w = t.width(MONO, px(18.0, s), &label) / s + 36.0;
            let x = (x0 + (x1 - x0) * part - w / 2.0).clamp(x0, x1 - w);
            r.rrect(x * s, 848.0 * s, w * s, 44.0 * s, 12.0 * s, WHITE);
            t.draw(r, MONO, px(18.0, s), (x + 18.0) * s, 877.0 * s, &label, BLACK);
            r.rrect((x0 + (x1 - x0) * part - 9.0) * s, (y - 4.0) * s, 18.0 * s, 18.0 * s, 9.0 * s, WHITE);
        }
        self.paint_toolbar(r, t, sv);
    }

    fn paint_toolbar(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        let tools = self.tools();
        let sleeping = self.sleep_at.map(|at| format!("{}m", ((at - sv.now) / 60.0).ceil().max(1.0) as i64)).or(self.sleep_end.then(|| "End".to_string())).unwrap_or_default();
        let sub_on = if self.subs.inner.is_some() { "On".to_string() } else { self.subs.on.and_then(|i| self.subs.list.get(i)).map(|tr| tr.lang.clone()).unwrap_or_default() };
        let labels: Vec<(&str, String)> = tools.iter().map(|tool| match tool {
            Tool::Subtitles => ("Subtitles", sub_on.clone()),
            Tool::Quality => ("Quality", self.quality_label()),
            Tool::Audio => ("Audio", self.dash_audios().map_or(String::new(), |(langs, at)| Self::lang_label(&langs[at]))),
            Tool::Speed => ("Speed", rate_name(self.rate())),
            Tool::Chapters => ("Chapters", String::new()),
            Tool::Party => ("Watch party", self.party_rows.first().and_then(|r| r.strip_prefix("Code ")).map(|r| r.split(' ').next().unwrap_or("").to_string()).unwrap_or_default()),
            Tool::Picture => ("Picture", super::FITS[self.fit_ix].1.to_string()),
            Tool::Sleep => ("Sleep", sleeping.clone()),
            Tool::Next => ("Next episode", String::new()),
        }).collect();
        let widths: Vec<f32> = labels.iter().map(|(a, b)| 52.0 + t.width(SEMIBOLD, px(18.0, s), a) / s + if b.is_empty() { 0.0 } else { 8.0 + t.width(REGULAR, px(18.0, s), b) / s } + 22.0).collect();
        let total: f32 = widths.iter().sum::<f32>() + 20.0;
        let mut x = 960.0 - total / 2.0;
        r.rrect(x * s, 989.0 * s, total * s, 58.0 * s, 29.0 * s, BAR);
        r.ring(x * s, 989.0 * s, total * s, 58.0 * s, 29.0 * s, 1.0, EDGE);
        x += 10.0;
        for (i, (tool, (name, value))) in tools.iter().zip(&labels).enumerate() {
            let lit = self.focus == Focus::Tool(i);
            pointer::spot(s, x, 996.0, widths[i], 44.0, pointer::TOOL, i);
            if lit {
                r.rrect(x * s, 996.0 * s, widths[i] * s, 44.0 * s, 22.0 * s, LIT);
            }
            let (ink, faint): (Color, Color) = if lit { (BLACK, [0, 0, 0, 158]) } else { (WHITE, INK_FAINT) };
            let icon = match tool {
                Tool::Subtitles => &vicon::SUBTITLES,
                Tool::Quality => &vicon::QUALITY,
                Tool::Audio => &vicon::AUDIO,
                Tool::Speed => &vicon::SPEED,
                Tool::Party => &vicon::PARTY,
                Tool::Chapters => &vicon::CHAPTERS,
                Tool::Picture => &vicon::PICTURE,
                Tool::Sleep => &vicon::SLEEP,
                Tool::Next => &vicon::NEXT,
            };
            vicon::draw(r, icon, (x + 30.0) * s, 1018.0 * s, 22.0 * s, ink);
            let nw = t.draw(r, SEMIBOLD, px(18.0, s), (x + 52.0) * s, 1025.0 * s, name, ink);
            t.draw(r, REGULAR, px(18.0, s), (x + 60.0) * s + nw, 1025.0 * s, value, faint);
            if let Some((open, row)) = self.menu.filter(|(open, _)| open == tool) {
                // The open tool's list, over the toolbar, headed by its name.
                let rows = self.rows(open);
                let w = rows.iter().map(|l| t.width(MEDIUM, px(18.0, s), l) / s).fold(170.0, f32::max) + 96.0;
                let h = rows.len() as f32 * 52.0 + 54.0;
                let (mx, my) = ((x + widths[i] / 2.0 - w / 2.0).clamp(56.0, 1864.0 - w), 975.0 - h);
                r.rrect(mx * s, my * s, w * s, h * s, 18.0 * s, [28, 28, 30, 250]);
                crate::point::cover(mx * s, my * s, w * s, h * s);
                r.ring(mx * s, my * s, w * s, h * s, 18.0 * s, 1.0, [255, 255, 255, 36]);
                t.draw(r, MEDIUM, px(15.0, s), (mx + 20.0) * s, (my + 30.0) * s, name, INK_FAINT);
                let current = self.current(open);
                for (ri, label) in rows.iter().enumerate() {
                    let ry = my + 44.0 + ri as f32 * 52.0;
                    pointer::spot(s, mx + 6.0, ry, w - 12.0, 50.0, pointer::MENU, ri);
                    if ri == row {
                        r.rrect((mx + 6.0) * s, ry * s, (w - 12.0) * s, 50.0 * s, 12.0 * s, [255, 255, 255, 40]);
                        r.ring((mx + 6.0) * s, ry * s, (w - 12.0) * s, 50.0 * s, 12.0 * s, 2.0 * s, [255, 255, 255, 200]);
                    }
                    t.draw(r, SEMIBOLD, px(18.0, s), (mx + 24.0) * s, (ry + 32.0) * s, label, if ri == row { WHITE } else { INK_DIM });
                    if ri == current {
                        vicon::draw(r, &vicon::CHECK, (mx + w - 34.0) * s, (ry + 25.0) * s, 22.0 * s, WHITE);
                    }
                }
            }
            x += widths[i];
        }
        let _ = SLEEPS;
    }

    fn paint_up_next(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services, controls: bool) {
        let (Some(_), Some(ep)) = (self.offered, &self.next_ep) else { return };
        let s = sv.s;
        let (w, h) = (560.0, 168.0);
        let (x, y) = (1864.0 - w, if controls { 640.0 } else { 850.0 });
        r.rrect(x * s, y * s, w * s, h * s, 22.0 * s, [24, 24, 27, 244]);
        pointer::spot(s, x, y, w, h, pointer::UP_NEXT, 0);
        r.ring((x - 3.0) * s, (y - 3.0) * s, (w + 6.0) * s, (h + 6.0) * s, 25.0 * s, 3.0 * s, WHITE);
        t.draw(r, MONO, px(13.0, s), (x + 28.0) * s, (y + 40.0) * s, "UP NEXT", INK_FAINT);
        let name = if ep.title.is_empty() { format!("Season {} · Episode {}", ep.season, ep.number) } else { format!("S{}E{} · {}", ep.season, ep.number, ep.title) };
        let name = t.ellipsis(SEMIBOLD, px(24.0, s), &name, (w - 56.0) * s, false);
        t.draw(r, SEMIBOLD, px(24.0, s), (x + 28.0) * s, (y + 82.0) * s, &name, WHITE);
        let words = match (&self.up, self.count_left(sv)) {
            (Up::Ready(_), Some(left)) => format!("Starts in {}  ·  OK: now  ·  Back: not now", left.ceil().max(1.0) as i64),
            (Up::Ready(_), None) => "OK: play it  ·  Back: not now".to_string(),
            (Up::Choose, _) => "OK: choose a stream  ·  Back: not now".to_string(),
            _ => "Finding it in the same release…".to_string(),
        };
        t.draw(r, REGULAR, px(17.0, s), (x + 28.0) * s, (y + 122.0) * s, &words, INK_DIM);
        if let Some(left) = self.count_left(sv) {
            let part = 1.0 - left / prefs::countdown(&sv.prefs);
            r.rrect((x + 28.0) * s, (y + 142.0) * s, (w - 56.0) * s, 6.0 * s, 3.0 * s, [255, 255, 255, 40]);
            r.rrect((x + 28.0) * s, (y + 142.0) * s, ((w - 56.0) * part).max(6.0) * s, 6.0 * s, 3.0 * s, WHITE);
        }
    }

    /// What this stream is, on a card: picture, sound, file, where it came from.
    fn paint_info(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        let sound = self.audio.get(self.audio_ix).cloned().unwrap_or_default();
        let source = [self.play.sig.addon.as_str(), self.play.sig.name.as_str()].iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        let length = self.dur_ms.map(clock).unwrap_or_default();
        let held = self.held.as_ref().and_then(|h| h.stats()).map(|st| {
            let ahead = self.ahead_ms().map_or(String::new(), |ms| format!("{} held ahead · ", clock(ms)));
            let speed = if st.speed > 0 { format!(" · arriving at {:.1} Mb/s", st.speed as f64 * 8.0 / 1e6) } else { String::new() };
            format!("{ahead}{} MB in memory{speed}", st.held >> 20)
        });
        let facts: Vec<(&str, String)> = [("BUFFER", held.unwrap_or_default()), ("PICTURE", self.video.clone()), ("SOUND", sound), ("FILE", [self.container.clone(), length].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")), ("FROM", source), ("NAME", self.play.sig.file.clone())].into_iter().filter(|(_, v)| !v.is_empty()).collect();
        let (x, y, w) = (56.0, 120.0, 900.0);
        let h = 96.0 + facts.len().max(1) as f32 * 62.0;
        r.rrect(x * s, y * s, w * s, h * s, 24.0 * s, [22, 22, 25, 246]);
        // A click anywhere puts the details away, as any press does.
        pointer::spot(s, 0.0, 0.0, 1920.0, 1080.0, pointer::INFO, 0);
        r.ring(x * s, y * s, w * s, h * s, 24.0 * s, 1.0, [255, 255, 255, 40]);
        t.draw(r, SEMIBOLD, px(28.0, s), (x + 36.0) * s, (y + 60.0) * s, "About this stream", WHITE);
        if facts.is_empty() {
            t.draw(r, REGULAR, px(18.0, s), (x + 36.0) * s, (y + 112.0) * s, "The TV has not said anything about it yet.", INK_DIM);
        }
        for (i, (label, value)) in facts.iter().enumerate() {
            let ly = y + 112.0 + i as f32 * 62.0;
            t.draw(r, MONO, px(12.0, s), (x + 36.0) * s, ly * s, label, INK_FAINT);
            let value = t.ellipsis(MEDIUM, px(19.0, s), value, (w - 72.0) * s, false);
            t.draw(r, MEDIUM, px(19.0, s), (x + 36.0) * s, (ly + 28.0) * s, &value, WHITE);
        }
    }

    /// A stream that did not play: the controls' frame, the title, and why.
    fn paint_failure(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        let why = self.failed.clone().or(self.player.as_ref().err().cloned()).unwrap_or_default();
        if why.is_empty() {
            return; // closed on the way to the next episode
        }
        circle(r, 73.0, 63.0, 58.0, s, true);
        pointer::round(s, 73.0, 63.0, 58.0, pointer::TOP, 0);
        vicon::draw(r, &vicon::BACK, 73.0 * s, 63.0 * s, 26.0 * s, WHITE);
        t.draw(r, MONO, px(13.0, s), 56.0 * s, 430.0 * s, "DID NOT PLAY", INK_FAINT);
        t.draw(r, SEMIBOLD, px(44.0, s), 56.0 * s, 492.0 * s, &self.play.title, WHITE);
        t.draw(r, REGULAR, px(20.0, s), 56.0 * s, 540.0 * s, &self.play.line(), INK_DIM);
        let text = format!("This stream did not play on this TV. Try another one. ({why})");
        let w = t.width(MEDIUM, px(18.0, s), &text) / s + 74.0;
        notice(r, t, s, 56.0 + w / 2.0, 600.0, &text, [229, 9, 20, 255]);
        t.draw(r, MEDIUM, px(18.0, s), 56.0 * s, 720.0 * s, "Back: choose another stream", WHITE);
    }
}
