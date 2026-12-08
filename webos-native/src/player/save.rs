//! What the player keeps: where the viewer stopped, and which plays are not the film at all.
use super::{Focus, PlayerScreen, STAND_IN_MS};
use crate::progress;
use crate::ui::Services;

impl PlayerScreen {
    /// A film or an episode that lasts a couple of minutes is not the film: a debrid add-on sends such a
    /// clip ("still downloading", "limit reached") when its service cannot hand the file over. It is
    /// never noted as watched and never leads to the next episode.
    pub(super) fn stand_in(&self) -> bool {
        matches!(self.play.watch.kind.as_str(), "movie" | "series") && !self.play.watch.id.is_empty() && self.dur_ms.is_some_and(|d| d > 0 && d < STAND_IN_MS)
    }

    pub(super) fn save(&mut self, sv: &Services) {
        self.saved_at = sv.now;
        if self.stand_in() {
            return;
        }
        if let Some(dur) = self.dur_ms {
            let pos = if self.ended { dur } else { self.pos_ms };
            progress::note(&sv.agent, &sv.progress, &self.play.watch, pos as f64 / 1000.0, dur as f64 / 1000.0);
        }
    }

    /// How much playing time is held ahead of the picture: what the TV holds itself, and what this
    /// app holds beyond where the TV is reading.
    pub(super) fn ahead_ms(&self) -> Option<i64> {
        let mine = self.held.as_ref().and_then(|h| h.stats()).zip(self.dur_ms.filter(|d| *d > 0)).filter(|(st, _)| st.len > 0).map(|(st, dur)| (st.ahead as f64 / st.len as f64 * dur as f64) as i64);
        match (mine, self.tv_ahead_ms) {
            (None, 0) => None,
            (mine, tv) => Some(mine.unwrap_or(0) + tv),
        }
    }

    pub(super) fn controls_shown(&self, now: f32) -> bool {
        now < self.chrome_until || self.paused || !self.started || self.buffering || self.menu.is_some() || self.info || self.scrub.is_some() || self.focus != Focus::Idle
    }
}
