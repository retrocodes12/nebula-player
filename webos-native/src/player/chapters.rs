//! A file's chapters, as the web player uses them: marks on the scrubber, a
//! list to jump from, and an episode's recap, intro and closing credits found
//! from their names when no other source knows them.
use super::PlayerScreen;
use crate::prefs;
use crate::skip::Segments;
use crate::ui::Services;

fn op_or_ed(n: &str, head: &str) -> bool {
    n.strip_prefix(head).is_some_and(|rest| rest.trim_start().chars().all(|c| c.is_ascii_digit()))
}

pub fn is_recap(n: &str) -> bool {
    n == "recap" || n == "the story so far" || n == "previously" || n.starts_with("previously ") || n == "last time" || n.starts_with("last time ")
}

pub fn is_intro(n: &str) -> bool {
    op_or_ed(n, "op") || matches!(n, "opening" | "opening credits" | "opening theme" | "opening title" | "opening titles" | "opening song" | "intro" | "introduction" | "main title" | "main titles" | "title sequence" | "titles" | "theme song")
}

pub fn is_outro(n: &str) -> bool {
    op_or_ed(n, "ed") || matches!(n, "ending" | "ending credits" | "ending theme" | "ending song" | "outro" | "credits" | "end credits" | "closing" | "closing credits" | "end title" | "end titles")
}

fn is_after(n: &str) -> bool {
    matches!(n, "preview" | "pv" | "next" | "next episode" | "next preview" | "next episode preview") || n == "next time" || n.starts_with("next time ")
}

/// The recap, intro and closing credits the chapters name (seconds). The closing credits count only when nothing
/// but a preview follows them: a scene after the credits is not walked out on.
pub fn segments(list: &[(f64, String)], dur: f64) -> Segments {
    let mut s = Segments::default();
    if dur <= 0.0 {
        return s;
    }
    for (i, (at, name)) in list.iter().enumerate() {
        let end = list.get(i + 1).map_or(dur, |c| c.0);
        let (len, n) = (end - at, name.trim().to_lowercase());
        if s.recap.is_none() && is_recap(&n) && (5.0..=300.0).contains(&len) && *at < dur / 2.0 {
            s.recap = Some((*at, end));
        } else if s.intro.is_none() && is_intro(&n) && (10.0..=240.0).contains(&len) && *at < dur / 2.0 {
            s.intro = Some((*at, end));
        } else if s.outro.is_none() && is_outro(&n) && *at > dur / 2.0 && list[i + 1..].iter().all(|c| is_after(&c.1.trim().to_lowercase())) {
            s.outro = Some((*at, dur));
        }
    }
    s
}

impl PlayerScreen {
    /// Fills the recap, intro and credits no other source gave, from the chapters' names (episodes only).
    pub(super) fn chapter_skips(&mut self) {
        let Some(dur) = self.dur_ms.filter(|d| *d > 0) else { return };
        if self.play.watch.kind == "movie" || self.chapters().is_empty() {
            return;
        }
        let from = segments(self.chapters(), dur as f64 / 1000.0);
        let have = &mut self.segments;
        have.recap = have.recap.or(from.recap);
        have.intro = have.intro.or(from.intro);
        have.outro = have.outro.or(from.outro);
    }

    /// The intro or recap being offered for skipping, unless skipping is off.
    pub(super) fn skip_offer(&self, sv: &Services) -> Option<(&'static str, f64)> {
        // A party guest skips for nobody: the host's skip moves everyone.
        if prefs::skip_mode(&sv.prefs) == "off" || !self.started || self.party_guest {
            return None;
        }
        self.segments.at(self.live_ms(sv.now) as f64 / 1000.0)
    }

    /// The list for the Chapters tool: "12:04 · Name".
    pub(super) fn chapter_rows(&self) -> Vec<String> {
        self.chapters().iter().enumerate().map(|(i, (at, name))| {
            let name = if name.trim().is_empty() { format!("Chapter {}", i + 1) } else { name.clone() };
            format!("{} \u{b7} {name}", super::clock((*at * 1000.0) as i64))
        }).collect()
    }

    /// The chapter playing now (its place in the list).
    pub(super) fn chapter_now(&self, now_ms: i64) -> usize {
        self.chapters().iter().rposition(|(at, _)| (*at * 1000.0) as i64 <= now_ms).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(list: &[(f64, &str)]) -> Vec<(f64, String)> {
        list.iter().map(|(a, n)| (*a, n.to_string())).collect()
    }

    #[test]
    fn an_episodes_parts_are_found_from_its_chapter_names() {
        let list = ch(&[(0.0, "Previously on"), (40.0, "Opening Credits"), (130.0, "Part A"), (1300.0, "End Credits"), (1380.0, "Preview")]);
        let s = segments(&list, 1420.0);
        assert_eq!((s.recap, s.intro, s.outro), (Some((0.0, 40.0)), Some((40.0, 130.0)), Some((1300.0, 1420.0))));
        // A scene after the credits: they are not skipped.
        let after = ch(&[(0.0, "Intro"), (60.0, "Story"), (1300.0, "Credits"), (1350.0, "Stinger")]);
        assert_eq!(segments(&after, 1400.0).outro, None);
        // "OP 2" is an opening; a 5-minute "Intro" chapter is not one to skip.
        assert!(is_intro("op 2") && is_outro("ed1"));
        assert_eq!(segments(&ch(&[(0.0, "Intro"), (400.0, "Story")]), 2000.0).intro, None);
    }
}
