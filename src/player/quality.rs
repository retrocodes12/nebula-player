//! The player's Quality list, as in the web player: Auto, or one picture
//! size, named the way the web player names them (by width or height, so a wide
//! film's 1920×818 is "1080p"; two sizes with one name are one choice, the
//! larger played). A DASH stream is put together again by this app at that
//! size; an HLS stream's master playlist is handed to the TV with only that
//! size's variants. Either way the stream opens again at the same second.
use super::{open, PlayerScreen};
use crate::ui::Services;

/// The web player's rungs: (wide side at least, short side at least, name).
const RUNGS: [(u32, u32, &str); 8] = [(3200, 1800, "4K"), (2240, 1260, "1440p"), (1600, 900, "1080p"), (1120, 600, "720p"), (720, 420, "480p"), (560, 300, "360p"), (380, 200, "240p"), (240, 130, "144p")];

/// A picture size's name ("1080p"), as the web player's `resName`.
fn name(w: u32, h: u32) -> String {
    let (big, small) = (w.max(h), if w == 0 { h } else { w.min(h) });
    RUNGS.iter().find(|(b, s, _)| big >= *b || small >= *s).map_or_else(|| format!("{small}p"), |r| r.2.to_string())
}

/// One choice per name: (name, the height played for it), best first.
fn choices(sizes: &[(u32, u32)]) -> Vec<(String, u32)> {
    let mut out: Vec<(String, u32)> = Vec::new();
    for &(w, h) in sizes {
        let n = name(w, h);
        if !out.iter().any(|(m, _)| *m == n) {
            out.push((n, h));
        }
    }
    out
}

impl PlayerScreen {
    /// The picture sizes this stream offers, tallest first (empty: nothing to choose).
    pub(super) fn heights(&self) -> Vec<(u32, u32)> {
        if let Some(m) = &self.made {
            return m.heights.lock().map(|h| h.clone()).unwrap_or_default();
        }
        self.relayed.as_ref().map(|r| r.heights()).unwrap_or_default()
    }

    pub(super) fn has_qualities(&self) -> bool {
        choices(&self.heights()).len() > 1
    }

    pub(super) fn quality_rows(&self) -> Vec<String> {
        std::iter::once("Auto".to_string()).chain(choices(&self.heights()).into_iter().map(|c| c.0)).collect()
    }

    pub(super) fn quality_now(&self) -> usize {
        let cap = crate::dash::cap();
        if cap == 0 {
            return 0;
        }
        choices(&self.heights()).iter().position(|c| c.1 == cap).map_or(0, |i| i + 1)
    }

    /// The value shown beside the tool's name.
    pub(super) fn quality_label(&self) -> String {
        match crate::dash::cap() {
            0 => "Auto".to_string(),
            cap => self.heights().iter().find(|s| s.1 == cap).map_or(format!("{cap}p"), |s| name(s.0, s.1)),
        }
    }

    pub(super) fn choose_quality(&mut self, row: usize, sv: &Services) {
        let height = if row == 0 { 0 } else { choices(&self.heights()).get(row - 1).map_or(0, |c| c.1) };
        if height == crate::dash::cap() {
            return;
        }
        crate::dash::set_cap(height);
        crate::log(&format!("player: quality {}", self.quality_label()));
        // Opened again from this second (a live stream from its live edge).
        let at = if self.live || !self.started { self.resume_ms } else { Some(self.pos_ms.max(0)) };
        self.player = Err(String::new());
        (self.made, self.held, self.relayed) = (None, None, None);
        let o = open::open(&self.play, sv, at, crate::fed::wanted());
        let fed = o.made.as_ref().is_some_and(|m| m.frames.is_some());
        (self.made, self.held, self.relayed, self.player) = (o.made, o.held, o.relayed, o.player);
        self.resume_ms = at.filter(|_| !fed);
        (self.started, self.failed, self.opened, self.buffering) = (false, None, None, false);
        self.subs.note = (format!("Quality: {}", self.quality_label()), sv.now + 3.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_the_web_player_names_them() {
        assert_eq!(name(1920, 818), "1080p");
        assert_eq!(name(3840, 1636), "4K");
        assert_eq!(name(1280, 546), "720p");
        assert_eq!(name(0, 540), "480p");
        // Two sizes with one name are one choice; the larger is played.
        assert_eq!(choices(&[(1920, 1090), (1920, 1080), (1280, 720)]), vec![("1080p".to_string(), 1090), ("720p".to_string(), 720)]);
    }
}
