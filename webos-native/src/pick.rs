//! The order of a title's stream rows and the pick the player can make by
//! itself, as the web player does them (Settings › Streams): a quality floor,
//! "As listed", "Best quality first" or "Smallest first", and after a short
//! wait the release chosen last time, or the first row.
use crate::prefs::{self, Shared};

/// A resolution's place: 4 for 4K down to 1 for SD, 0 when the row does not say.
pub fn rank(res: &str) -> u8 {
    match res {
        "4K" => 4,
        "1080p" => 3,
        "720p" => 2,
        "SD" => 1,
        _ => 0,
    }
}

/// Bytes in a size the release line gave ("12.4 GB"); None when it gave none.
pub fn bytes(size: &str) -> Option<f64> {
    let (n, unit) = size.split_once(' ')?;
    let n: f64 = n.parse().ok()?;
    Some(n * if unit == "GB" { 1e9 } else { 1e6 })
}

/// The lowest quality shown ("Any" = 0).
pub fn floor(p: &Shared) -> u8 {
    match prefs::text(p, "minRes").as_str() {
        "720" => 2,
        "1080" => 3,
        "2160" => 4,
        _ => 0,
    }
}

/// "listed", "quality" or "size".
pub fn sort(p: &Shared) -> &'static str {
    match prefs::text(p, "streamSort").as_str() {
        "quality" => "quality",
        "size" => "size",
        _ => "listed",
    }
}

/// "same", "first", or "" when the viewer picks.
pub fn auto(p: &Shared) -> &'static str {
    match prefs::text(p, "autoPick").as_str() {
        "same" => "same",
        "first" => "first",
        _ => "",
    }
}

/// Seconds the list is shown before the pick is made.
pub fn wait(p: &Shared) -> f32 {
    match prefs::text(p, "pickWait").as_str() {
        "3" => 3.0,
        "10" => 10.0,
        _ => 6.0,
    }
}

/// The words split on anything that is not a letter or a digit, lower case.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric() && c != '+' && c != '-').filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// A row whose only named sound is DTS: an LG lists no sound track for it and plays the picture in silence.
pub fn no_sound(name: &str, title: &str, file: &str) -> bool {
    let all = format!("{name} {title} {file}").to_lowercase().replace([':', '.'], " ");
    let w = words(&all);
    let dts = w.iter().any(|x| x == "dts" || x.starts_with("dts-") || x == "dtshd" || x == "dts-hd" || x == "dtsx");
    let other = w.iter().any(|x| matches!(x.as_str(), "ddp" | "dd+" | "dd" | "eac3" | "e-ac3" | "e-ac-3" | "ac3" | "ac-3" | "aac" | "opus" | "mp3" | "flac" | "atmos" | "truehd")) || all.contains("dolby digital") || all.contains("true hd") || w.iter().any(|x| x.starts_with("ddp") || x.starts_with("aac") || x.starts_with("eac3"));
    dts && !other
}

/// One row as the order sees it: whether it plays here, its resolution and its size.
pub struct Key {
    /// Its only sound is one this TV plays in silence: below the rows that play with sound.
    pub silent: bool,
    /// The add-on's place among those that answered: rows are ordered within each add-on.
    pub group: usize,
    pub playable: bool,
    pub res: &'static str,
    pub size: String,
}

/// The rows to show, in order: rows under the floor are left out (rows that do not say stay); within each
/// add-on, rows that cannot play here go last and the rest keep the add-on's order or are sorted (a stable sort).
pub fn order(keys: &[Key], floor: u8, sort: &str) -> Vec<usize> {
    let mut out: Vec<usize> = (0..keys.len()).filter(|i| floor == 0 || rank(keys[*i].res) == 0 || rank(keys[*i].res) >= floor).collect();
    out.sort_by(|a, b| {
        let (x, y) = (&keys[*a], &keys[*b]);
        let sink = y.playable.cmp(&x.playable).then(x.silent.cmp(&y.silent));
        let by = match sort {
            "quality" => rank(y.res).cmp(&rank(x.res)),
            // Unknown sizes last.
            "size" => bytes(&x.size).unwrap_or(f64::INFINITY).total_cmp(&bytes(&y.size).unwrap_or(f64::INFINITY)),
            _ => std::cmp::Ordering::Equal,
        };
        x.group.cmp(&y.group).then(sink).then(by)
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(playable: bool, res: &'static str, size: &str) -> Key {
        Key { group: 0, silent: false, playable, res, size: size.to_string() }
    }

    #[test]
    fn rows_are_floored_and_ordered_as_the_web_player_orders_them() {
        let keys = [key(true, "720p", "2 GB"), key(false, "4K", "60 GB"), key(true, "4K", "20 GB"), key(true, "", ""), key(true, "SD", "700 MB"), key(true, "1080p", "4.5 GB")];
        assert_eq!(order(&keys, 0, "listed"), [0, 2, 3, 4, 5, 1]);
        assert_eq!(order(&keys, 0, "quality"), [2, 5, 0, 4, 3, 1]);
        assert_eq!(order(&keys, 0, "size"), [4, 0, 5, 2, 3, 1]);
        // 1080p and up, and the row that says nothing about its quality.
        assert_eq!(order(&keys, 3, "listed"), [2, 3, 5, 1]);
        // A second add-on's rows stay after the first's, whatever the order.
        let two = [Key { group: 1, ..key(true, "4K", "") }, key(true, "720p", "")];
        assert_eq!(order(&two, 0, "quality"), [1, 0]);
        // A film whose only sound is DTS goes under the ones with sound.
        let quiet = [Key { silent: true, ..key(true, "4K", "") }, key(true, "1080p", "")];
        assert_eq!(order(&quiet, 0, "listed"), [1, 0]);
        assert!(no_sound("4K", "Film.2024.2160p.BluRay.DTS-HD.MA.5.1.x265", ""));
        assert!(!no_sound("4K", "Film.2024.2160p.DTS-HD.MA.5.1.DDP5.1.x265", ""));
        assert!(!no_sound("1080p", "Film.2024.WEB-DL.DDP5.1.H.264", ""));
    }
}
