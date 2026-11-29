//! Reading a stream row the way the web player's release cards do: what the
//! release is (source, codec), its resolution, its marks (Dolby Vision, HDR,
//! Atmos…), its size and seeds, and the file's name. Add-ons write all of this
//! as free text, each in its own way, so everything here is a best reading.
#[derive(Default, Debug, PartialEq)]
pub struct Release {
    /// "BDRemux", "HEVC": what follows the title on the card.
    pub tags: Vec<&'static str>,
    /// "4K", "1080p"…; empty when the row does not say.
    pub res: &'static str,
    pub marks: Vec<&'static str>,
    pub size: String,
    pub seeds: String,
    /// The release's year, when its file name carries one.
    pub year: String,
    /// The file or release name, for the card's last line.
    pub file: String,
    /// The add-on's own words for the row, without what the card already shows.
    pub label: String,
    /// The release's title read from its file name, the og's way ("Nebula Promo", "The Dark Knight 2008").
    pub title: String,
    /// The og's badge pictures for it: the first picture mark and the first sound mark (`crate::badges`).
    pub badges: Vec<&'static str>,
    /// The service inside the add-on that has it ("⚙️ TorrentGalaxy" → "TorrentGalaxy").
    pub provider: String,
}

/// Words that end a release's title (the og's `RC_STOP`).
const STOP: &[&str] = &["2160p", "1080p", "1080i", "720p", "576p", "480p", "360p", "4k", "uhd", "web", "webrip", "webdl", "web-dl", "bluray", "blu-ray", "bdrip", "brrip", "bdremux", "hdtv", "dvdrip", "remux", "hdr", "hdr10", "dv", "dovi", "x264", "x265", "h264", "h265", "hevc", "avc", "av1", "10bit", "8bit", "amzn", "nf", "dsnp", "hmax", "atvp", "imax", "hybrid", "multi", "dual", "repack", "proper", "extended", "unrated", "uncut", "complete", "internal", "limited", "webm", "ddp", "dd", "aac", "truehd", "atmos", "dts"];

/// A release's title from its file name (the og's `relTitle`): the words up to a year (kept), an episode mark or a
/// release word; a leading "[Group]" is dropped.
pub fn title_of(file: &str) -> String {
    let base = file.rsplit(['/', '\\']).next().unwrap_or("");
    let lower = base.to_lowercase();
    let base = [".mkv", ".mp4", ".m4v", ".avi", ".webm", ".mov", ".ts", ".wmv", ".flv"].iter().find(|e| lower.ends_with(*e)).map_or(base, |e| &base[..base.len() - e.len()]);
    let mut n = base.replace(['.', '_'], " ").split_whitespace().collect::<Vec<_>>().join(" ");
    while n.starts_with('[') {
        match n.find(']') {
            Some(end) => n = n[end + 1..].trim_start().to_string(),
            None => break,
        }
    }
    let toks: Vec<&str> = n.split(' ').collect();
    let is_year = |t: &str| {
        let t = t.trim_matches(['(', ')']);
        t.len() == 4 && (t.starts_with("19") || t.starts_with("20")) && t.bytes().all(|b| b.is_ascii_digit())
    };
    let mut out: Vec<String> = Vec::new();
    if let Some(yi) = (1..toks.len()).find(|i| is_year(toks[*i])) {
        out.extend(toks[..yi].iter().map(|t| t.to_string()));
        out.push(toks[yi].trim_matches(['(', ')']).to_string());
    } else {
        for (i, t) in toks.iter().enumerate() {
            let tl = t.to_lowercase().replace(['(', ')'], "");
            let episode = tl.starts_with('s') && tl.len() > 1 && {
                let rest = &tl[1..];
                let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                (1..=2).contains(&digits.len()) && (rest.len() == digits.len() || rest[digits.len()..].starts_with('e'))
            };
            if i > 0 && (STOP.contains(&tl.as_str()) || episode || t.starts_with(['[', '{'])) {
                break;
            }
            out.push(t.to_string());
        }
    }
    let r = out.join(" ").trim_end_matches([' ', '-', '\u{2013}', ':']).to_string();
    if r.chars().count() >= 2 { r.chars().take(80).collect() } else { String::new() }
}

fn has(tokens: &[String], any: &[&str]) -> bool {
    tokens.iter().any(|t| any.contains(&t.as_str()))
}

/// The number and unit before a "GB" or "MB" in `text` ("12.4 GB").
fn size_of(text: &str) -> String {
    let lower = text.to_lowercase();
    for unit in ["gb", "mb"] {
        let mut from = 0;
        while let Some(at) = lower[from..].find(unit) {
            let end = from + at;
            let head = lower[..end].trim_end();
            let digits: String = head.chars().rev().take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',').collect::<String>().chars().rev().collect();
            let after_ok = lower[end + 2..].chars().next().map_or(true, |c| !c.is_ascii_alphanumeric());
            if digits.chars().any(|c| c.is_ascii_digit()) && after_ok {
                return format!("{} {}", digits.replace(',', "."), unit.to_uppercase());
            }
            from = end + 2;
        }
    }
    String::new()
}

/// The count after a seeders mark (the person emoji most torrent add-ons use, or the word).
fn seeds_of(text: &str) -> String {
    for mark in ["👤", "👥", "Seeders:", "seeders:", "Seeds:", "seeds:"] {
        if let Some(at) = text.find(mark) {
            let digits: String = text[at + mark.len()..].trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
            if !digits.is_empty() {
                return digits;
            }
        }
    }
    String::new()
}

pub fn parse(name: &str, title: &str) -> Release {
    let text = format!("{name}\n{title}");
    let lower = text.to_lowercase();
    let tokens: Vec<String> = lower.split(|c: char| !c.is_ascii_alphanumeric() && c != '+').filter(|t| !t.is_empty()).map(str::to_string).collect();
    let mut rel = Release { size: size_of(&text), seeds: seeds_of(&text), ..Release::default() };
    rel.res = if has(&tokens, &["2160p", "4k", "uhd"]) {
        "4K"
    } else if has(&tokens, &["1080p", "1080i", "fhd"]) {
        "1080p"
    } else if has(&tokens, &["720p"]) {
        "720p"
    } else if has(&tokens, &["480p", "576p", "sd"]) {
        "SD"
    } else {
        ""
    };
    let source = if has(&tokens, &["remux", "bdremux"]) {
        "BDRemux"
    } else if has(&tokens, &["bluray", "bdrip", "brrip", "blu"]) {
        "BluRay"
    } else if has(&tokens, &["webrip"]) {
        "WEBRip"
    } else if has(&tokens, &["webdl", "web"]) {
        "WEB-DL"
    } else if has(&tokens, &["hdtv"]) {
        "HDTV"
    } else if has(&tokens, &["cam", "hdcam", "telesync", "hdts"]) {
        "CAM"
    } else {
        ""
    };
    let codec = if has(&tokens, &["hevc", "x265", "h265"]) || lower.contains("h.265") {
        "HEVC"
    } else if has(&tokens, &["av1"]) {
        "AV1"
    } else if has(&tokens, &["avc", "x264", "h264"]) || lower.contains("h.264") {
        "AVC"
    } else {
        ""
    };
    rel.tags = [source, codec].into_iter().filter(|t| !t.is_empty()).collect();
    for (mark, found) in [
        ("DV", has(&tokens, &["dv", "dovi"]) || lower.contains("dolby vision")),
        ("HDR10+", has(&tokens, &["hdr10+", "hdr10plus"])),
        ("HDR", has(&tokens, &["hdr", "hdr10"])),
        ("ATMOS", has(&tokens, &["atmos"])),
        ("TrueHD", has(&tokens, &["truehd"])),
        ("DTS", tokens.iter().any(|t| t.starts_with("dts"))),
        ("DD+", has(&tokens, &["ddp", "ddp5", "eac3", "dd+"]) || lower.contains("ddp")),
    ] {
        if found {
            rel.marks.push(mark);
        }
    }
    // The file's name: the first line that reads like one (dots for spaces, or a video ending).
    rel.file = title.lines().map(str::trim).find(|l| [".mkv", ".mp4", ".avi", ".m2ts"].iter().any(|e| l.to_lowercase().contains(e)) || (l.matches('.').count() >= 3 && !l.contains(' '))).or_else(|| title.lines().map(str::trim).find(|l| !l.is_empty())).unwrap_or("").to_string();
    rel.year = rel.file.split(|c: char| !c.is_ascii_digit()).find(|t| t.len() == 4 && (t.starts_with("19") || t.starts_with("20"))).unwrap_or("").to_string();
    // The add-on's own label: its words that are not already on the card, and that this font can draw.
    let shown = ["4k", "2160p", "1080p", "720p", "480p", "hdr", "hdr10", "dv", "hevc", "uhd", "sd", "fhd"];
    rel.label = name.split_whitespace().filter(|w| w.is_ascii() && !shown.contains(&w.to_lowercase().as_str())).collect::<Vec<_>>().join(" ");
    rel.title = title_of(&rel.file);
    rel.badges = crate::badges::of(&lower, &tokens);
    rel.provider = title.split('\u{2699}').nth(1).map(|rest| rest.trim_start_matches('\u{fe0f}').trim().split('\n').next().unwrap_or("").trim().to_string()).unwrap_or_default();
    rel
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remux_row_is_read_whole() {
        let r = parse("Torrentio\n4k DV | HDR", "The.Dark.Knight.2008.UHD.BluRay.2160p.TrueHD.5.1.DV.HEVC.HYBRID.REMUX-FraMeSToR.mkv\n👤 154 💾 53.75 GB ⚙️ TorrentGalaxy");
        assert_eq!(r.res, "4K");
        assert_eq!(r.tags, ["BDRemux", "HEVC"]);
        assert_eq!(r.marks, ["DV", "HDR", "TrueHD"]);
        assert_eq!((r.size.as_str(), r.seeds.as_str(), r.year.as_str()), ("53.75 GB", "154", "2008"));
        assert!(r.file.ends_with("FraMeSToR.mkv"));
        assert_eq!(r.label, "Torrentio |");
    }

    #[test]
    fn a_web_row_with_atmos_and_a_plain_row() {
        let r = parse("[TB⚡] Comet 1080p", "You.Can.See.Everything.2026.1080p.AMZN.WEB-DL.DDP5.1.Atmos.H.264-GRP.mp4\n12.4GB");
        assert_eq!((r.res, r.size.as_str()), ("1080p", "12.4 GB"));
        assert_eq!(r.tags, ["WEB-DL", "AVC"]);
        assert_eq!(r.marks, ["ATMOS", "DD+"]);
        assert_eq!(r.label, "Comet");
        let plain = parse("Fixture", "Watch on the site");
        assert_eq!((plain.res, plain.size.as_str(), plain.file.as_str()), ("", "", "Watch on the site"));
        assert!(plain.tags.is_empty() && plain.marks.is_empty());
    }

    #[test]
    fn sizes_need_a_number_and_a_whole_unit() {
        assert_eq!(size_of("size 700 MB here"), "700 MB");
        assert_eq!(size_of("1,4 GB"), "1.4 GB");
        assert_eq!(size_of("no size, just GBR"), "");
        assert_eq!(size_of("GB"), "");
    }
}
