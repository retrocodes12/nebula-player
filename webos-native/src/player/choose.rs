//! What a choice in the player's tool bar does, and putting a subtitle file on screen.
use super::{PlayerScreen, Tool, FITS, RATES, SLEEPS};
use crate::prefs;
use crate::subs;
use crate::ui::Services;
use std::sync::mpsc::channel;

impl PlayerScreen {
    pub(super) fn choose(&mut self, tool: Tool, row: usize, sv: &Services) {
        match tool {
            Tool::Audio if self.dash_audios().is_some() => self.choose_dash_audio(row, sv),
            Tool::Audio => {
                self.audio_ix = row;
                if let Ok(p) = &self.player {
                    p.select_audio(row);
                }
            }
            Tool::Speed => {
                // The clock restarts from here at the new speed.
                (self.pos_ms, self.pos_at, self.rate_ix) = (self.live_ms(sv.now), sv.now, row);
                if let Ok(p) = &mut self.player {
                    p.set_rate(RATES[row]);
                }
            }
            Tool::Chapters => {
                if let Some((at, name)) = self.chapters().get(row).cloned() {
                    let ms = (at * 1000.0) as i64 + 50;
                    self.seek(ms, sv.now);
                    self.subs.note = (if name.trim().is_empty() { format!("Chapter {}", row + 1) } else { name }, sv.now + 3.0);
                }
            }
            Tool::Party => self.party_choose(row, sv),
            Tool::Quality => self.choose_quality(row, sv),
            Tool::Picture => {
                prefs::set(&sv.agent, &sv.prefs, "fit", serde_json::json!(FITS[row].0));
                self.apply_fit(sv);
            }
            Tool::Sleep => {
                let minutes = SLEEPS[row].1;
                self.sleep_ix = row;
                self.sleep_end = minutes == u32::MAX;
                self.sleep_at = (minutes > 0 && minutes != u32::MAX).then(|| sv.now + minutes as f32 * 60.0);
            }
            Tool::Subtitles | Tool::Next => {}
        }
    }

    /// Shows one of the offered subtitle files (its place in the list), or none.
    pub(super) fn show_sub(&mut self, ix: Option<usize>, sv: &Services) {
        if let (Some(_), Ok(p)) = (self.subs.inner.take(), &self.player) {
            p.select_text(None);
        }
        (self.subs.on, self.subs.cues, self.subs.loading) = (None, Vec::new(), None);
        if let Some(track) = ix.and_then(|i| self.subs.list.get(i)).cloned() {
            if self.show_own(ix.unwrap_or(0), &track) {
                return;
            }
            let (tx, rx) = channel();
            subs::fetch_file(sv.agent.clone(), track.url.clone(), tx);
            self.subs.loading = ix.map(|i| (i, rx));
        }
    }
}
