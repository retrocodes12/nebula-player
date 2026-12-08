//! What the player looks after every frame: the sound track in the viewer's
//! language, subtitle files arriving and the automatic choice among them,
//! intros skipped by themselves.
use super::{PlayerScreen, Tool};
use crate::prefs;
use crate::subs;
use crate::ui::Services;

impl PlayerScreen {
    /// The sound track in the viewer's language is chosen once, when the tracks are known.
    pub(super) fn tick_audio(&mut self, sv: &Services) {
        if self.audio_settled || self.audio.len() < 2 {
            return;
        }
        self.audio_settled = true;
        // English when the viewer chose no language (the web player's fallback is the device's own).
        let want = prefs::lang(&sv.prefs, "audioLang");
        let lang_of = |name: &str| name.split(" · ").next().and_then(subs::lang_key);
        if want.is_empty() || lang_of(&self.audio[0]) == Some(want.as_str()) {
            return;
        }
        if let Some(ix) = self.audio.iter().position(|a| lang_of(a) == Some(want.as_str())) {
            self.choose(Tool::Audio, ix, sv);
        }
    }

    pub(super) fn tick_subs(&mut self, sv: &Services) {
        let mut arrived = false;
        while let Ok(found) = self.subs.rx.try_recv() {
            self.subs.waiting = self.subs.waiting.saturating_sub(1);
            self.subs.raw.extend(found);
            arrived = true;
        }
        if arrived {
            self.rank(sv);
        }
        let answer = self.subs.loading.as_ref().and_then(|(ix, rx)| rx.try_recv().ok().map(|a| (*ix, a)));
        {
            if let Some((ix, answer)) = answer {
                self.subs.loading = None;
                match answer {
                    Some(cues) => (self.subs.on, self.subs.cues) = (Some(ix), cues),
                    None if !self.subs.settled && self.subs.tried < 3 => {
                        // The automatic choice moves on to the next file of the same language.
                        self.subs.tried += 1;
                        let lang = self.subs.list[ix].lang.clone();
                        let after = self.subs.list.iter().enumerate().skip(ix + 1).find(|(_, t)| t.lang == lang).map(|(i, _)| i);
                        self.show_sub(after, sv);
                    }
                    None => self.subs.note = ("That subtitle file could not be read. Try another.".to_string(), sv.now + 5.0),
                }
                if self.subs.loading.is_none() {
                    self.subs.settled = true;
                }
            }
        }
        // Settings › Subtitles when a video starts: once every add-on has answered (or eight seconds in).
        if self.subs.settled || !self.started || self.subs.loading.is_some() || (self.subs.waiting > 0 && sv.now - self.subs.asked_at < 8.0) {
            return;
        }
        let mode = prefs::sub_start(&sv.prefs);
        let names = [subs::lang_name(&prefs::lang(&sv.prefs, "subLang")), subs::lang_name(&prefs::lang(&sv.prefs, "subLang2"))];
        let pick = names.iter().find_map(|n| self.subs.list.iter().position(|t| &t.lang == n)).or(if mode == "always" && !self.subs.list.is_empty() { Some(0) } else { None });
        match pick {
            Some(ix) if mode != "off" => self.show_sub(Some(ix), sv),
            _ => self.subs.settled = true,
        }
    }

    pub(super) fn tick_skip(&mut self, sv: &Services) {
        if let Ok(found) = self.segments_rx.try_recv() {
            self.segments = found;
        }
        if prefs::skip_mode(&sv.prefs) != "auto" {
            return;
        }
        if let Some((_, end)) = self.skip_offer(sv) {
            if end != self.auto_skipped {
                self.auto_skipped = end;
                self.seek((end * 1000.0) as i64, sv.now);
            }
        }
    }

    /// What tells one set of subtitle lines from the next: the moment, shifted, and how many lines.
    pub(super) fn sub_key(&self, now: f32) -> (i64, usize) {
        let lines = subs::at(&self.subs.cues, self.live_ms(now) - self.subs.offset);
        (lines.first().map_or(-1, |l| l.as_ptr() as i64), lines.len())
    }
}
