//! Where an episode's recap, intro and credits are, from Nebula's shared list,
//! so the player can offer to skip them.
use crate::account::CLOUD;
use crate::addon;
use serde_json::Value;
use std::sync::mpsc::Sender;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Segments {
    /// Start and end in seconds.
    pub recap: Option<(f64, f64)>,
    pub intro: Option<(f64, f64)>,
    pub outro: Option<(f64, f64)>,
}

/// Only episodes of a known show have segments: "tt123:1:2".
pub fn known(id: &str) -> bool {
    let mut parts = id.split(':');
    let show = parts.next().unwrap_or("");
    let numbers: Vec<&str> = parts.collect();
    show.starts_with("tt") && show[2..].chars().all(|c| c.is_ascii_digit()) && show.len() > 2 && numbers.len() == 2 && numbers.iter().all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

pub fn parse(v: &Value) -> Segments {
    let seg = |k: &str| {
        let (a, b) = (v[k]["start"].as_f64()?, v[k]["end"].as_f64()?);
        (b - a >= 1.0).then_some((a, b))
    };
    Segments { recap: seg("recap"), intro: seg("intro"), outro: seg("outro") }
}

pub fn fetch(agent: ureq::Agent, id: &str, tx: Sender<Segments>) {
    if !known(id) {
        return;
    }
    let url = format!("{CLOUD}/v1/skip?id={}", addon::url_part(id));
    std::thread::spawn(move || {
        if let Some(v) = addon::get_json(&agent, &url) {
            let _ = tx.send(parse(&v));
        }
    });
}

impl Segments {
    /// The recap or intro `t` (seconds) sits inside with at least a second left: what it is, and where it ends.
    pub fn at(&self, t: f64) -> Option<(&'static str, f64)> {
        [("Skip recap", self.recap), ("Skip intro", self.intro)].into_iter().find_map(|(name, seg)| seg.filter(|(a, b)| t >= *a && t < b - 1.0).map(|(_, b)| (name, b)))
    }

    /// The credits have begun.
    pub fn in_outro(&self, t: f64) -> bool {
        self.outro.is_some_and(|(a, _)| t >= a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn segments_are_read_and_found() {
        let s = parse(&json!({ "recap": { "start": 0, "end": 40 }, "intro": { "start": 62.5, "end": 120 }, "outro": { "start": 2500, "end": 2600 }, "junk": { "start": 5, "end": 5.2 } }));
        assert_eq!(s.at(10.0), Some(("Skip recap", 40.0)));
        assert_eq!(s.at(39.5), None);
        assert_eq!(s.at(100.0), Some(("Skip intro", 120.0)));
        assert_eq!(s.at(500.0), None);
        assert!(!s.in_outro(2400.0) && s.in_outro(2550.0));
        assert_eq!(parse(&json!({ "intro": { "start": 5, "end": 5.5 } })), Segments::default());
    }

    #[test]
    fn only_episodes_are_asked_about() {
        assert!(known("tt0903747:1:2"));
        assert!(!known("tt0903747"));
        assert!(!known("kitsu:1:2"));
        assert!(!known("tt:1:2"));
        assert!(!known("tt12:1:x"));
    }
}
