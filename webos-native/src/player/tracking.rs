//! The play reported to the tracking services the profile has connected
//! (`crate::track`): started, paused, stopped, with how far it got.
use super::PlayerScreen;
use crate::track::{self, Config, Doc, Scrobble};
use crate::ui::Services;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(super) struct Tracking {
    scrobble: Scrobble,
    /// The client ids and the profile's connections, once read (None until then, or with nothing connected).
    ready: Arc<Mutex<Option<(Config, Arc<Mutex<Doc>>)>>>,
}

impl Tracking {
    pub fn new(kind: &str, id: &str, agent: &ureq::Agent) -> Tracking {
        let scrobble = Scrobble::new(kind, id);
        let ready: Arc<Mutex<Option<(Config, Arc<Mutex<Doc>>)>>> = Arc::default();
        if scrobble.items.0.is_some() || scrobble.items.1.is_some() || scrobble.items.2.is_some() {
            let (agent, slot) = (agent.clone(), ready.clone());
            std::thread::spawn(move || {
                let Some(doc) = track::load(&agent).filter(Doc::any) else { return };
                let cfg = track::config(&agent);
                if let Ok(mut s) = slot.lock() {
                    *s = Some((cfg, Arc::new(Mutex::new(doc))));
                }
            });
        }
        Tracking { scrobble, ready }
    }
}

impl PlayerScreen {
    fn track_pct(&self, sv: &Services) -> Option<f64> {
        let dur = self.dur_ms.filter(|d| *d > 0 && !self.live)?;
        Some(((self.live_ms(sv.now) as f64 / dur as f64 * 100.0).clamp(0.0, 100.0) * 100.0).round() / 100.0)
    }

    /// The picture moved or stopped: said a moment later if it still holds.
    pub(super) fn track_want(&mut self, state: &str, sv: &Services) {
        if !self.stand_in() {
            self.tracking.scrobble.want(state, sv.now);
        }
    }

    pub(super) fn tick_tracking(&mut self, sv: &Services) {
        let pct = self.track_pct(sv);
        let Some((ev, pct)) = self.tracking.scrobble.due(sv.now, pct) else { return };
        if let Some((cfg, doc)) = self.tracking.ready.lock().ok().and_then(|r| r.clone()) {
            track::send(&sv.agent, &cfg, &doc, &self.tracking.scrobble.items, &ev, pct);
        }
    }

    /// The play is over (it ended, or the viewer left): the last word.
    pub(super) fn track_stop(&mut self, ended: bool, sv: &Services) {
        let pct = if ended { Some(100.0) } else { self.track_pct(sv) };
        let Some(pct) = self.tracking.scrobble.stop(pct) else { return };
        if let Some((cfg, doc)) = self.tracking.ready.lock().ok().and_then(|r| r.clone()) {
            track::send(&sv.agent, &cfg, &doc, &self.tracking.scrobble.items, "stop", pct);
        }
    }
}
