//! What a playback is: the stream, the title it belongs to, and for an episode
//! the show around it, so that the next episode can follow in the same release.
use crate::addon::{Episode, Stream};
use crate::progress::Watch;
use std::sync::Arc;

/// A show's episodes, as the title page had them.
pub struct Series {
    pub episodes: Vec<Episode>,
}

/// What told one stream row from the others: enough to find its twin for another episode.
#[derive(Clone, Default)]
pub struct Sig {
    pub addon: String,
    /// The row's own label, on one line.
    pub name: String,
    pub file: String,
    pub binge: String,
    /// "4K", "1080p"…
    pub res: String,
}

#[derive(Clone)]
pub struct Play {
    /// The film's or the show's name.
    pub title: String,
    /// "S1E2 · The episode's name", empty for a film.
    pub episode: String,
    pub url: String,
    pub watch: Watch,
    pub sig: Sig,
    /// Subtitle files that came with the stream: (language, address).
    pub subs: Vec<(String, String)>,
    /// Headers the stream's server must be sent.
    pub headers: Vec<(String, String)>,
    /// Keys the add-on supplied for a protected stream.
    pub keys: Vec<(String, String)>,
    pub series: Option<Arc<Series>>,
    /// Start over: from the beginning, whatever the viewer's place (the web player's per-play Start over).
    pub fresh: bool,
}

pub fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn episode_line(e: &Episode) -> String {
    if e.title.is_empty() {
        format!("S{}E{}", e.season, e.number)
    } else {
        format!("S{}E{} · {}", e.season, e.number, e.title)
    }
}

impl Play {
    pub fn new(watch: Watch, episode: &str, stream: &Stream, addon: &str, res: &str, series: Option<Arc<Series>>) -> Play {
        let sig = Sig { addon: addon.to_string(), name: one_line(&stream.name), file: stream.file.clone(), binge: stream.binge.clone(), res: res.to_string() };
        Play { title: watch.name.clone(), episode: episode.to_string(), url: stream.url.clone(), watch, sig, subs: stream.subs.clone(), headers: stream.headers.clone(), keys: stream.keys.clone(), series, fresh: false }
    }

    /// A bare address with a name, nothing known about it (a typed address, a test).
    pub fn bare(title: &str, url: &str) -> Play {
        // Development: `NEBULA_PLAY_AS=movie:tt0111161` says what a test address is.
        let watch = std::env::var("NEBULA_PLAY_AS").ok().and_then(|v| v.split_once(':').map(|(k, i)| Watch { kind: k.into(), id: i.into(), ..Watch::default() })).unwrap_or_default();
        Play { title: title.to_string(), episode: String::new(), url: url.to_string(), watch, sig: Sig::default(), subs: Vec::new(), headers: Vec::new(), keys: Vec::new(), series: None, fresh: false }
    }

    /// The line under the title: the episode, the resolution, where it came from.
    pub fn line(&self) -> String {
        [self.episode.as_str(), self.sig.res.as_str(), self.sig.addon.as_str()].iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(" · ")
    }

    /// The episode after this one: the next of its season, else the first of the next season. Specials lead nowhere.
    pub fn next_episode(&self) -> Option<&Episode> {
        let eps = &self.series.as_ref()?.episodes;
        let here = eps.iter().find(|e| e.id == self.watch.id)?;
        if here.season == 0 {
            return None;
        }
        eps.iter().filter(|e| e.season > 0 && (e.season, e.number) > (here.season, here.number)).min_by_key(|e| (e.season, e.number))
    }

    /// This playback moved on to `next`, with the stream found for it.
    pub fn following(&self, next: &Episode, stream: &Stream) -> Play {
        let watch = Watch { id: next.id.clone(), ..self.watch.clone() };
        Play::new(watch, &episode_line(next), stream, &self.sig.addon, &self.sig.res, self.series.clone())
    }
}

const QUALITY: [&str; 30] = [
    "2160p", "1080p", "720p", "576p", "480p", "4k", "uhd", "web", "webrip", "webdl", "bluray", "bdrip", "brrip", "hdtv", "dvdrip", "remux", "hdr", "hdr10", "dv", "x264", "x265", "h264", "h265", "hevc", "avc", "av1", "10bit", "amzn", "nf",
    "proper",
];

fn episode_token(t: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    if let Some(rest) = t.strip_prefix('s') {
        if let Some((a, b)) = rest.split_once('e') {
            return digits(a) && b.split('e').all(digits);
        }
    }
    if let Some((a, b)) = t.split_once('x') {
        return digits(a) && digits(b);
    }
    t.strip_prefix("ep").or(t.strip_prefix('e')).is_some_and(digits)
}

/// What stays the same in a release's file names from one episode to the next:
/// the show's words before the episode mark, and everything from the first
/// quality word after it (the group included). Empty when the name marks no episode.
pub fn release_key(file: &str) -> String {
    let name = file.rsplit('/').next().unwrap_or(file).to_lowercase();
    let stem = match name.rsplit_once('.') {
        Some((stem, ext)) if ext.len() <= 4 && ext.chars().all(|c| c.is_ascii_alphanumeric()) && !ext.chars().all(|c| c.is_ascii_digit()) => stem,
        _ => name.as_str(),
    };
    let tokens: Vec<&str> = stem.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()).collect();
    let Some(at) = tokens.iter().position(|t| episode_token(t)) else { return String::new() };
    let after = &tokens[at + 1..];
    let tail = match after.iter().position(|t| QUALITY.contains(t)) {
        Some(q) => after[q..].join("."),
        None => after.last().copied().unwrap_or("").to_string(),
    };
    format!("{}|{}", tokens[..at].join("."), tail)
}

/// The row of `rows` (one add-on's answer for another episode) that is the same
/// release as `sig`: by the add-on's own mark, else by file name, else by the
/// same label. None when nothing matches: the viewer chooses.
pub fn twin(rows: &[Stream], sig: &Sig) -> Option<usize> {
    let playable = |s: &&Stream| !s.url.is_empty();
    let by = |test: &dyn Fn(&Stream) -> bool| rows.iter().position(|s| playable(&s) && test(s));
    if !sig.binge.is_empty() {
        if let Some(i) = by(&|s| s.binge == sig.binge) {
            return Some(i);
        }
    }
    let key = release_key(&sig.file);
    if !key.is_empty() {
        if let Some(i) = by(&|s| release_key(&s.file) == key) {
            return Some(i);
        }
    }
    // A label alone tells little ("4K"): it counts only when no row named a file at all.
    if sig.file.is_empty() && !sig.name.is_empty() {
        return by(&|s| s.file.is_empty() && one_line(&s.name) == sig.name);
    }
    None
}

/// `stream` is the release `sig` describes (the same file, or its twin for another episode).
pub fn matches(stream: &Stream, sig: &Sig) -> bool {
    (!sig.file.is_empty() && stream.file == sig.file) || twin(std::slice::from_ref(stream), sig).is_some()
}

fn picks_file() -> std::path::PathBuf {
    crate::account::data_dir().join(format!("picks_{}.json", crate::account::viewer().0))
}

/// The title a pick is remembered under: a show's episodes share one ("series:tt123").
pub fn pick_key(kind: &str, id: &str) -> String {
    format!("{kind}:{}", if kind == "series" { id.split(':').next().unwrap_or(id) } else { id })
}

/// Notes which stream the viewer chose for a title, so the same release is offered first next time (on this device).
pub fn remember(kind: &str, id: &str, sig: &Sig) {
    let mut all: serde_json::Value = std::fs::read(picks_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).filter(serde_json::Value::is_object).unwrap_or_else(|| serde_json::json!({}));
    // The list does not grow for ever: past three hundred titles it starts again.
    if all.as_object().is_some_and(|o| o.len() > 300) {
        all = serde_json::json!({});
    }
    all[pick_key(kind, id)] = serde_json::json!({ "addon": sig.addon, "name": sig.name, "file": sig.file, "binge": sig.binge, "res": sig.res });
    let _ = std::fs::create_dir_all(crate::account::data_dir());
    let _ = std::fs::write(picks_file(), all.to_string());
}

pub fn recall(kind: &str, id: &str) -> Option<Sig> {
    let all: serde_json::Value = serde_json::from_slice(&std::fs::read(picks_file()).ok()?).ok()?;
    let rec = all.get(pick_key(kind, id))?;
    let text = |k: &str| rec[k].as_str().unwrap_or("").to_string();
    Some(Sig { addon: text("addon"), name: text("name"), file: text("file"), binge: text("binge"), res: text("res") })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(season: u32, number: u32) -> Episode {
        Episode { id: format!("tt1:{season}:{number}"), season, number, title: format!("Part {number}"), ..Episode::default() }
    }

    fn playing(id: &str) -> Play {
        let series = Series { episodes: vec![ep(1, 1), ep(1, 2), ep(2, 1), ep(0, 1)] };
        Play { title: "Show".into(), episode: String::new(), url: "http://x".into(), watch: Watch { kind: "series".into(), id: id.into(), ..Watch::default() }, sig: Sig::default(), subs: Vec::new(), headers: Vec::new(), keys: Vec::new(), series: Some(Arc::new(series)), fresh: false }
    }

    #[test]
    fn the_next_episode_crosses_seasons_and_stops_at_the_last() {
        assert_eq!(playing("tt1:1:1").next_episode().map(|e| e.id.as_str()), Some("tt1:1:2"));
        assert_eq!(playing("tt1:1:2").next_episode().map(|e| e.id.as_str()), Some("tt1:2:1"));
        assert!(playing("tt1:2:1").next_episode().is_none());
        assert!(playing("tt1:0:1").next_episode().is_none());
        assert!(playing("tt9:1:1").next_episode().is_none());
    }

    #[test]
    fn a_release_is_known_by_what_its_file_names_share() {
        let a = release_key("The.Show.S01E02.The.One.With.1080p.WEB.x264-GRP.mkv");
        assert_eq!(a, "the.show|1080p.web.x264.grp");
        assert_eq!(release_key("/files/The.Show.S01E03.Another.Name.1080p.WEB.x264-GRP.mkv"), a);
        assert_ne!(release_key("The.Show.S01E03.Another.Name.2160p.WEB.x265-OTHER.mkv"), a);
        assert_eq!(release_key("Show 1x04 [Fansub].mp4"), "show|fansub");
        assert_eq!(release_key("A.Film.2024.1080p.BluRay.mkv"), "");
    }

    #[test]
    fn a_shows_episodes_share_one_remembered_pick() {
        assert_eq!(pick_key("series", "tt1:2:3"), "series:tt1");
        assert_eq!(pick_key("movie", "tt9"), "movie:tt9");
        let sig = Sig { file: "Show.S01E02.1080p.WEB-GRP.mkv".into(), ..Sig::default() };
        let stream = |file: &str| Stream { file: file.into(), url: "http://x".into(), ..Stream::default() };
        assert!(matches(&stream("Show.S01E02.1080p.WEB-GRP.mkv"), &sig));
        assert!(matches(&stream("Show.S01E05.1080p.WEB-GRP.mkv"), &sig));
        assert!(!matches(&stream("Show.S01E05.720p.WEB-ZZZ.mkv"), &sig));
    }

    #[test]
    fn the_twin_is_the_same_release_or_nothing() {
        let row = |file: &str, binge: &str, name: &str, url: &str| Stream { file: file.into(), binge: binge.into(), name: name.into(), url: url.into(), ..Stream::default() };
        let rows = [row("Show.S01E03.720p.WEB-AAA.mkv", "", "A", "http://1"), row("Show.S01E03.1080p.WEB-GRP.mkv", "g1", "A", ""), row("Show.S01E03.1080p.WEB-GRP.mkv", "g1", "A", "http://3")];
        let sig = |file: &str, binge: &str, name: &str| Sig { file: file.into(), binge: binge.into(), name: name.into(), ..Sig::default() };
        // The add-on's own mark wins, and a row that cannot play is passed over.
        assert_eq!(twin(&rows, &sig("", "g1", "")), Some(2));
        assert_eq!(twin(&rows, &sig("Show.S01E02.720p.WEB-AAA.mkv", "", "")), Some(0));
        assert_eq!(twin(&rows, &sig("Show.S01E02.480p.DVD-ZZZ.mkv", "", "A")), None);
        let plain = [row("", "", "Server 1", "http://a"), row("", "", "Server 2", "http://b")];
        assert_eq!(twin(&plain, &sig("", "", "Server 2")), Some(1));
    }
}
