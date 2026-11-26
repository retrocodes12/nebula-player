//! The file's own subtitle tracks and chapters, read by the app (`crate::inner`):
//! its text tracks join the Subtitles panel as "Built in" and take the viewer's
//! subtitle style; its chapters mark the scrubber.
use super::pictures::Pictures;
use super::PlayerScreen;
use crate::inner::{self, mkv::Kind, Index, Source};
use crate::subs::{self, Cue, Track};
use crate::ui::Services;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(super) struct Own {
    src: Option<Arc<Source>>,
    rx: Option<Receiver<Index>>,
    pub index: Option<Index>,
    /// Lines still arriving for the track on screen, and the switch that stops their reading.
    more: Option<Receiver<Vec<Cue>>>,
    stop: Arc<Mutex<bool>>,
    /// A picture track on screen, and ones put away whose last picture the GPU still holds.
    pub pictures: Option<Pictures>,
    pub retired: Vec<Pictures>,
    /// Seekr's scrub pictures for what plays, once its length is known (`crate::seekr`).
    pub seekr: Option<crate::seekr::Seekr>,
    pub seekr_asked: bool,
}

/// The label of a file's own track: its name, else the language with Forced or SDH.
const PREFIX: &str = "inner:";
const PICTURES: &str = "pgs:";

impl Own {
    /// Starts reading a plain file's index (not a playlist, not a stream put together here).
    pub fn open(agent: &ureq::Agent, url: &str, headers: &[(String, String)]) -> Own {
        let plain = (url.starts_with("http://") || url.starts_with("https://")) && !crate::dash::is_dash(url) && !url.split(['?', '#']).next().unwrap_or("").to_lowercase().ends_with(".m3u8");
        if !plain {
            return Own::default();
        }
        let (src, rx) = inner::start(agent.clone(), url, headers.to_vec());
        Own { src: Some(src), rx: Some(rx), index: None, more: None, stop: Arc::default(), pictures: None, retired: Vec::new(), seekr: None, seekr_asked: false }
    }

    fn halt(&mut self) {
        if let Ok(mut s) = self.stop.lock() {
            *s = true;
        }
        self.stop = Arc::default();
        self.more = None;
        if let Some(p) = self.pictures.take() {
            self.retired.push(p);
        }
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        self.halt();
    }
}

impl PlayerScreen {
    /// Takes in the file's index when it arrives, and lines as they are read.
    pub(super) fn tick_own(&mut self, sv: &Services) {
        if let Some(ix) = self.own.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.own.rx = None;
            let mut seen: Vec<String> = Vec::new();
            // Words before pictures, each kind in the file's own order.
            let order = ix.tracks.iter().filter(|t| t.kind != Kind::Pgs).chain(ix.tracks.iter().filter(|t| t.kind == Kind::Pgs));
            for t in order {
                let lang = subs::lang_key(&t.lang).map_or_else(|| t.lang.clone(), |k| subs::lang_name(k).to_string());
                let tag = if t.forced || t.name.to_lowercase().contains("forced") { " · Forced" } else if t.name.to_lowercase().contains("sdh") { " · SDH" } else { "" };
                let mut label = if t.name.trim().is_empty() { format!("{lang}{tag}") } else { t.name.trim().to_string() };
                if seen.contains(&label) {
                    label = format!("{label} {}", seen.iter().filter(|l| l.starts_with(&label)).count() + 1);
                }
                seen.push(label.clone());
                let prefix = if t.kind == Kind::Pgs { PICTURES } else { PREFIX };
                self.subs.raw.push(Track { lang, label, url: format!("{prefix}{}", t.num), addon: "Built in".into() });
            }
            self.own.index = Some(ix);
            self.rank(sv);
            // The file's own tracks came after the automatic choice: it is made again, unless the viewer chose.
            if !self.subs.chose && self.subs.on.is_none() && self.subs.inner.is_none() && self.subs.loading.is_none() {
                self.subs.settled = false;
            }
        }
        if let Some(rx) = &self.own.more {
            let mut got = false;
            while let Ok(batch) = rx.try_recv() {
                self.subs.cues.extend(batch);
                got = true;
            }
            if got {
                self.subs.cues.sort_by_key(|c| c.start);
            }
        }
    }

    /// Starts reading one of the file's own text tracks, if `track` is one: true when it is.
    /// The stream's address changed (a rescue went on with a fresh link or another release): what was read
    /// from the old file (its own tracks, its chapters, the stream's own subtitle files) goes, the new one is read.
    pub(super) fn renew_own(&mut self, sv: &Services) {
        let own_on = self.subs.on.and_then(|i| self.subs.list.get(i)).is_some_and(|t| t.addon == "Built in" || t.addon == "This stream");
        let mut old = std::mem::take(&mut self.own);
        old.halt();
        let mut retired = std::mem::take(&mut old.retired);
        retired.extend(old.pictures.take());
        drop(old);
        self.own = if self.made.is_some() { Own::default() } else { Own::open(&sv.agent, &self.play.url, &self.play.headers) };
        self.own.retired = retired;
        self.subs.raw.retain(|t| t.addon != "Built in" && t.addon != "This stream");
        self.subs.raw.extend(self.play.subs.iter().map(|(lang, url)| Track { lang: subs::lang_name(lang), label: String::new(), url: url.clone(), addon: "This stream".into() }));
        if own_on {
            // The track on screen belonged to the old file: the automatic choice is made again.
            (self.subs.on, self.subs.inner, self.subs.cues, self.subs.loading, self.subs.settled, self.subs.chose) = (None, None, Vec::new(), None, false, false);
        }
        self.rank(sv);
    }

    pub(super) fn show_own(&mut self, ix: usize, track: &Track) -> bool {
        self.own.halt();
        if let (Some(num), Some(src), Some(index)) = (track.url.strip_prefix(PICTURES).and_then(|n| n.parse::<u64>().ok()), self.own.src.clone(), self.own.index.as_ref()) {
            let Some(t) = index.tracks.iter().find(|t| t.num == num).cloned() else { return false };
            self.own.pictures = Some(Pictures::start(src, t, index.scale));
            // Pictures have no file to wait for: the choice is made.
            (self.subs.on, self.subs.settled) = (Some(ix), true);
            return true;
        }
        let (Some(num), Some(src), Some(index)) = (track.url.strip_prefix(PREFIX).and_then(|n| n.parse::<u64>().ok()), self.own.src.clone(), self.own.index.as_ref()) else { return false };
        let Some(t) = index.tracks.iter().find(|t| t.num == num).cloned() else { return false };
        let (first, more) = inner::lines(src, t, index.scale, self.pos_ms, self.own.stop.clone());
        self.subs.loading = Some((ix, first));
        self.own.more = Some(more);
        true
    }

    /// The file's chapters: (seconds, name).
    pub(super) fn chapters(&self) -> &[(f64, String)] {
        self.own.index.as_ref().map_or(&[], |i| &i.chapters)
    }
}
