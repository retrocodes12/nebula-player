//! The Subtitles panel over the picture, in the web player's three columns:
//! languages, the files in the highlighted language, then timing and looks.
use super::{rate_name, PlayerScreen, Tool, RATES, SLEEPS};
use crate::render::{Color, Renderer, BLACK, WHITE};
use crate::subs::{self, Style};
use crate::text::{Text, MEDIUM, MONO, REGULAR, SEMIBOLD};
use crate::ui::{px, Button, Services, INK_DIM, INK_FAINT};

const BUILT_IN: &str = "Built in";
const COLS: [f32; 3] = [88.0, 691.0, 1294.0];
const COL_W: f32 = 538.0;
const TOP: f32 = 158.0;
const PITCH: f32 = 57.0;
/// Rows that fit a column before it scrolls.
const FIT: usize = 15;
const NUDGES: [(&str, i64); 4] = [("Earlier by 0.5 s", -500), ("Earlier by 0.1 s", -100), ("Later by 0.1 s", 100), ("Later by 0.5 s", 500)];
const LOOKS: [&str; 6] = ["Size", "Colour", "Background", "Edge", "Position", "Bold"];

pub(super) struct Panel {
    col: usize,
    /// The highlighted row of each column.
    row: [usize; 3],
}

impl Panel {
    /// Opens on the language in force.
    pub(super) fn open(p: &PlayerScreen) -> Panel {
        let langs = p.sub_langs();
        let here = if p.subs.inner.is_some() { Some(BUILT_IN.to_string()) } else { p.subs.on.and_then(|i| p.subs.list.get(i)).map(|t| t.lang.clone()) };
        let at = here.and_then(|l| langs.iter().position(|(name, _)| *name == l)).map_or(0, |i| i + 1);
        Panel { col: 0, row: [at, 0, 0] }
    }
}

fn step(value: usize, len: usize) -> usize {
    (value + 1) % len
}

impl PlayerScreen {
    /// The languages on offer with how many files each has; the file's own tracks lead.
    pub(super) fn sub_langs(&self) -> Vec<(String, usize)> {
        let mut out: Vec<(String, usize)> = Vec::new();
        if !self.texts.is_empty() {
            out.push((BUILT_IN.to_string(), self.texts.len()));
        }
        for t in &self.subs.list {
            match out.iter_mut().find(|(name, _)| *name == t.lang) {
                Some((_, n)) => *n += 1,
                None => out.push((t.lang.clone(), 1)),
            }
        }
        out
    }

    /// The files of the highlighted language: what the row says, the add-on, and its place in the list.
    fn sub_files(&self, lang_row: usize) -> Vec<(String, String, usize)> {
        let langs = self.sub_langs();
        let Some((lang, _)) = lang_row.checked_sub(1).and_then(|i| langs.get(i)) else { return Vec::new() };
        if lang == BUILT_IN {
            return self.texts.iter().enumerate().map(|(i, name)| (subs::lang_name(name), "In the file".to_string(), i)).collect();
        }
        self.subs.list.iter().enumerate().filter(|(_, t)| &t.lang == lang).map(|(i, t)| (t.label.clone(), t.addon.clone(), i)).collect()
    }

    fn style(&self, sv: &Services) -> Style {
        sv.sub_style.lock().map(|d| Style::from(&d)).unwrap_or_default()
    }

    fn set_style(&self, style: &Style, sv: &Services) {
        subs::save_style(&sv.sub_style, style);
    }

    fn pick_file(&mut self, lang_row: usize, file_row: usize, sv: &Services) {
        let built_in = lang_row.checked_sub(1).and_then(|i| self.sub_langs().get(i).map(|(n, _)| n == BUILT_IN)).unwrap_or(false);
        let Some((_, _, ix)) = self.sub_files(lang_row).get(file_row).cloned() else { return };
        (self.subs.settled, self.subs.chose) = (true, true);
        if built_in {
            self.show_sub(None, sv);
            self.subs.inner = Some(ix);
            if let Ok(p) = &self.player {
                p.select_text(Some(ix));
            }
        } else {
            self.show_sub(Some(ix), sv);
        }
    }

    pub(super) fn panel_key(&mut self, b: Button, sv: &Services) {
        let Some(Panel { col, row }) = self.panel.as_ref().map(|p| Panel { col: p.col, row: p.row }) else { return };
        let lens = [self.sub_langs().len() + 1, self.sub_files(row[0]).len(), NUDGES.len() + 1 + LOOKS.len()];
        let mut next = Panel { col, row };
        match b {
            Button::Back | Button::Exit => {
                self.panel = None;
                return;
            }
            Button::Up if row[col] > 0 => next.row[col] -= 1,
            Button::Down if row[col] + 1 < lens[col] => next.row[col] += 1,
            Button::Left if col > 0 => next.col = if col == 2 && lens[1] == 0 { 0 } else { col - 1 },
            Button::Right if col < 2 => next.col = if col == 0 && lens[1] == 0 { 2 } else { col + 1 },
            Button::Ok => match col {
                0 if row[0] == 0 => {
                    (self.subs.settled, self.subs.chose) = (true, true);
                    self.show_sub(None, sv);
                }
                0 => {
                    self.pick_file(row[0], 0, sv);
                    next.row[1] = 0;
                }
                1 => self.pick_file(row[0], row[1], sv),
                _ => {
                    let at = row[2];
                    let mut style = self.style(sv);
                    if let Some((_, by)) = NUDGES.get(at) {
                        self.subs.offset += by;
                    } else if at == NUDGES.len() {
                        self.subs.offset = 0;
                    } else {
                        match at - NUDGES.len() - 1 {
                            0 => style.size = step(style.size, subs::SIZES.len()),
                            1 => style.color = step(style.color, subs::COLORS.len()),
                            2 => style.bg = step(style.bg, subs::BGS.len()),
                            3 => style.edge = step(style.edge, subs::EDGES.len()),
                            4 => style.pos = step(style.pos, subs::POSITIONS.len()),
                            _ => style.bold = !style.bold,
                        }
                        self.set_style(&style, sv);
                    }
                }
            },
            _ => {}
        }
        // Another language: its files start from the top.
        if next.row[0] != row[0] {
            next.row[1] = 0;
        }
        self.panel = Some(next);
    }

    /// The pointer rests on a row of the panel (`pair(column, row)`). True when the focus moved.
    pub(super) fn panel_point(&mut self, n: usize) -> bool {
        let (c, at) = crate::point::unpair(n as u64);
        let Some(row0) = self.panel.as_ref().map(|p| p.row[0]) else { return false };
        let len = match c {
            0 => self.sub_langs().len() + 1,
            1 => self.sub_files(row0).len(),
            _ => NUDGES.len() + 1 + LOOKS.len(),
        };
        let Some(p) = self.panel.as_mut() else { return false };
        if c > 2 || at >= len || (p.col, p.row[c]) == (c, at) {
            return false;
        }
        if c == 0 && p.row[0] != at {
            p.row[1] = 0; // another language: its files start from the top
        }
        (p.col, p.row[c]) = (c, at);
        true
    }

    pub(super) fn paint_panel(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let Some(Panel { col, row }) = self.panel.as_ref().map(|p| Panel { col: p.col, row: p.row }) else { return };
        let s = sv.s;
        r.fill(0.0, 0.0, 1920.0 * s, 1080.0 * s, [0, 0, 0, 236]);
        crate::point::cover_all(1920.0 * s, 1080.0 * s);
        t.draw(r, SEMIBOLD, px(38.0, s), 56.0 * s, 82.0 * s, "Subtitles", WHITE);
        for (i, head) in ["LANGUAGES", "SUBTITLES", "STYLE"].iter().enumerate() {
            t.draw(r, MONO, px(13.0, s), (COLS[i] + 14.0) * s, 139.0 * s, head, INK_FAINT);
            if i > 0 {
                r.fill((COLS[i] - 34.0) * s, 124.0 * s, 1.0_f32.max(s), 908.0 * s, [255, 255, 255, 30]);
            }
        }
        // One row of a column: lit when it is in force, ringed when it has the focus.
        // `n` is the row's place in its column, `at` where it is drawn (a long column scrolls).
        let line = |r: &mut Renderer, t: &mut Text, c: usize, at: usize, n: usize, label: &str, right: &str, on: bool, focused: bool| {
            let (x, y) = (COLS[c], TOP + PITCH * at as f32);
            super::pointer::spot(s, x, y, COL_W, 53.0, super::pointer::PANEL, crate::point::pair(c, n) as usize);
            let fill: Color = if on { [236, 236, 238, 255] } else if focused { [255, 255, 255, 34] } else { [255, 255, 255, 0] };
            r.rrect(x * s, y * s, COL_W * s, 53.0 * s, 12.0 * s, fill);
            if focused {
                r.ring((x - 3.0) * s, (y - 3.0) * s, (COL_W + 6.0) * s, 59.0 * s, 15.0 * s, 3.0 * s, WHITE);
            }
            let ink = if on { BLACK } else { WHITE };
            let label = t.ellipsis(MEDIUM, px(20.0, s), label, (COL_W - 190.0) * s, false);
            t.draw(r, MEDIUM, px(20.0, s), (x + 18.0) * s, (y + 34.0) * s, &label, ink);
            if on && right.is_empty() {
                crate::vicon::draw(r, &crate::vicon::CHECK, (x + COL_W - 30.0) * s, (y + 26.0) * s, 22.0 * s, BLACK);
            } else if !right.is_empty() {
                let right = t.ellipsis(REGULAR, px(16.0, s), right, 170.0 * s, false);
                let w = t.width(REGULAR, px(16.0, s), &right);
                t.draw(r, REGULAR, px(16.0, s), (x + COL_W - 18.0) * s - w, (y + 33.0) * s, &right, if on { [0, 0, 0, 170] } else { INK_FAINT });
            }
        };
        // Languages. A long list scrolls to keep the highlighted row in sight.
        let langs = self.sub_langs();
        let in_force = if self.subs.inner.is_some() { Some(BUILT_IN.to_string()) } else { self.subs.on.and_then(|i| self.subs.list.get(i)).map(|t| t.lang.clone()) };
        let skip = row[0].saturating_sub(FIT - 1);
        let mut names: Vec<(String, String, bool)> = vec![("Off".to_string(), String::new(), in_force.is_none() && self.subs.loading.is_none())];
        names.extend(langs.iter().map(|(name, n)| (name.clone(), n.to_string(), in_force.as_ref() == Some(name))));
        for (i, (name, count, on)) in names.iter().enumerate().skip(skip).take(FIT) {
            line(r, t, 0, i - skip, i, name, count, *on, col == 0 && row[0] == i);
        }
        if langs.is_empty() {
            let words = if self.subs.waiting > 0 { "Asking your add-ons…" } else { "No add-on has subtitles for this." };
            t.draw(r, REGULAR, px(18.0, s), (COLS[0] + 18.0) * s, (TOP + PITCH + 34.0) * s, words, INK_DIM);
        }
        // The files of the highlighted language.
        let files = self.sub_files(row[0]);
        let built_in = row[0].checked_sub(1).and_then(|i| langs.get(i)).is_some_and(|(n, _)| n == BUILT_IN);
        let skip = if col == 1 { row[1].saturating_sub(FIT - 1) } else { 0 };
        for (i, (label, addon, ix)) in files.iter().enumerate().skip(skip).take(FIT) {
            let on = if built_in { self.subs.inner == Some(*ix) } else { self.subs.on == Some(*ix) };
            let waiting = !built_in && self.subs.loading.as_ref().is_some_and(|(l, _)| l == ix);
            line(r, t, 1, i - skip, i, label, if waiting { "Loading…" } else { addon }, on, col == 1 && row[1] == i);
        }
        if sv.now < self.subs.note.1 {
            t.draw(r, REGULAR, px(17.0, s), (COLS[1] + 18.0) * s, 1010.0 * s, &self.subs.note.0, [255, 170, 160, 255]);
        }
        // Timing and looks.
        let style = self.style(sv);
        let secs = self.subs.offset as f32 / 1000.0;
        let timing = if self.subs.offset == 0 { "In sync".to_string() } else { format!("{} by {:.1} s", if secs > 0.0 { "Later" } else { "Earlier" }, secs.abs()) };
        for (i, (label, _)) in NUDGES.iter().enumerate() {
            line(r, t, 2, i, i, label, "", false, col == 2 && row[2] == i);
        }
        line(r, t, 2, NUDGES.len(), NUDGES.len(), "Back in sync", &timing, false, col == 2 && row[2] == NUDGES.len());
        let values = [subs::SIZES[style.size].1, subs::COLORS[style.color].1, subs::BGS[style.bg].1, subs::EDGES[style.edge].1, subs::POSITIONS[style.pos].1, if style.bold { "On" } else { "Off" }];
        for (i, label) in LOOKS.iter().enumerate() {
            let at = NUDGES.len() + 1 + i;
            line(r, t, 2, at, at, label, values[i], false, col == 2 && row[2] == at);
        }
        // A sample in the chosen look.
        let y = TOP + PITCH * (NUDGES.len() + 1 + LOOKS.len()) as f32 + 60.0;
        self.paint_lines(r, t, sv, &["Like this"], (COLS[2] + COL_W / 2.0, y), &style);
    }
}

impl PlayerScreen {
    /// The toolbar, as far as this stream and this TV allow.
    pub(super) fn tools(&self) -> Vec<Tool> {
        let reports = self.player.as_ref().is_ok_and(|p| p.reports());
        let mut out = vec![Tool::Subtitles];
        if self.has_qualities() {
            out.push(Tool::Quality);
        }
        if self.audio.len() > 1 || self.dash_audios().is_some() {
            out.push(Tool::Audio);
        }
        if reports {
            out.push(Tool::Speed);
        }
        if !self.chapters().is_empty() && !self.live {
            out.push(Tool::Chapters);
        }
        out.push(Tool::Party);
        out.push(Tool::Picture);
        out.push(Tool::Sleep);
        if self.next_ep.is_some() && !self.stand_in() && !self.party_guest {
            out.push(Tool::Next);
        }
        out
    }

    pub(super) fn rows(&self, tool: Tool) -> Vec<String> {
        match tool {
            Tool::Audio => self.dash_audios().map_or_else(|| self.audio.clone(), |(langs, _)| langs.iter().map(|l| Self::lang_label(l)).collect()),
            Tool::Quality => self.quality_rows(),
            Tool::Speed => RATES.iter().map(|r| rate_name(*r)).collect(),
            Tool::Chapters => self.chapter_rows(),
            Tool::Party => self.party_rows.clone(),
            Tool::Picture => super::FITS.iter().map(|(_, name)| name.to_string()).collect(),
            Tool::Sleep => SLEEPS.iter().map(|(name, _)| name.to_string()).collect(),
            Tool::Subtitles | Tool::Next => Vec::new(),
        }
    }

    pub(super) fn current(&self, tool: Tool) -> usize {
        match tool {
            Tool::Audio => self.dash_audios().map_or(self.audio_ix, |(_, at)| at),
            Tool::Quality => self.quality_now(),
            Tool::Speed => self.rate_ix,
            Tool::Picture => self.fit_ix,
            Tool::Chapters => self.chapter_now(self.pos_ms),
            Tool::Party => usize::MAX,
            _ => self.sleep_ix,
        }
    }
}
