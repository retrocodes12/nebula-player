//! The streams page opened from Continue Watching (the og's way in): the half-watched film or episode, its show
//! looked up meanwhile.
use super::Streams;
use crate::addon;
use crate::progress::Watch;
use crate::ui::Services;
use std::sync::mpsc::channel;

/// The film or the episode a Continue Watching card stands for: (type, id). The card holds the show; its episode is in
/// its corner's words ("S1 E3 · 20m left"), as its record had it.
pub fn card_target(item: &crate::addon::Item) -> (String, String) {
    let show_id = item.id.split(':').next().unwrap_or("").to_string();
    let numbers = |w: &str, mark: char| w.strip_prefix(mark).and_then(|n| n.parse::<u32>().ok());
    let mut words = item.note.split_whitespace();
    match (item.kind.as_str(), words.next().and_then(|w| numbers(w, 'S')), words.next().and_then(|w| numbers(w, 'E'))) {
        ("series", Some(se), Some(ep)) => (item.kind.clone(), format!("{show_id}:{se}:{ep}")),
        _ => (item.kind.clone(), item.id.clone()),
    }
}

impl Streams {
    /// Continue Watching's way in (the og's): a half-watched film or episode opens its streams to go on. An episode's
    /// show is looked up meanwhile, so the next one can follow it (`series`, filled when it comes).
    pub fn resume(item: &crate::addon::Item, sv: &Services) -> Streams {
        // The card holds the show; its episode is in its corner's words ("S1 E3 · 20m left"), as its record had it.
        let show_id = item.id.split(':').next().unwrap_or("").to_string();
        let numbers = |w: &str, mark: char| w.strip_prefix(mark).and_then(|n| n.parse::<u32>().ok());
        let mut words = item.note.split_whitespace();
        let ep = match (item.kind.as_str(), words.next().and_then(|w| numbers(w, 'S')), words.next().and_then(|w| numbers(w, 'E'))) {
            ("series", Some(se), Some(ep)) => Some((se, ep)),
            _ => None,
        };
        let episode = ep.map_or(String::new(), |(se, ep)| format!("S{se}E{ep} \u{b7} {}", item.name));
        let id = ep.map_or(item.id.clone(), |(se, ep)| format!("{show_id}:{se}:{ep}"));
        let watch = Watch { kind: item.kind.clone(), id, name: item.name.clone(), poster: item.poster.clone(), back: item.background.clone() };
        let mut me = Streams::new(watch, &item.year, &episode, None, sv);
        if !episode.is_empty() {
            let (tx, rx) = channel();
            let show = crate::addon::Item { id: show_id, ..item.clone() };
            addon::fetch_meta(sv.agent.clone(), sv.addons.clone(), show, tx);
            me.show_rx = Some(rx);
        }
        me
    }
}
