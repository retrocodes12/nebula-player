//! Settings › Picture size, as the web player has it: Fit, Fill or Stretch,
//! chosen from the player's tool bar and kept with the profile's settings.
use super::PlayerScreen;
use crate::prefs;
use crate::ui::Services;

/// The picture sizes, as the web player names them.
pub(super) const FITS: [(&str, &str); 3] = [("fit", "Fit"), ("fill", "Fill"), ("stretch", "Stretch")];

/// The picture's size in pixels from the TV's description of it ("3840×2160 · 23.98 fps · …").
pub(super) fn video_size(what: &str) -> Option<(u32, u32)> {
    let (w, h) = what.split(' ').next()?.split_once('\u{d7}')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

impl PlayerScreen {
    /// The picture size chosen in Settings, put on the TV's video layer (Fit needs nothing done).
    pub(super) fn apply_fit(&mut self, sv: &Services) {
        self.fit_ix = FITS.iter().position(|(k, _)| *k == prefs::text(&sv.prefs, "fit")).unwrap_or(0);
        // The place is told again every time, Fit too: the one told as the layer was made can come before the TV
        // has joined its video path to it, and is then lost (seen: a stream playing, its clock running, in black,
        // which played with a picture when opened again).
        if let Ok(p) = &self.player {
            p.size_picture(FITS[self.fit_ix].0, video_size(&self.video));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_is_read_from_the_tvs_description() {
        assert_eq!(video_size("3840\u{d7}2160 · 23.98 fps · Dolby Vision"), Some((3840, 2160)));
        assert_eq!(video_size("1280\u{d7}720"), Some((1280, 720)));
        assert_eq!(video_size(""), None);
    }
}
