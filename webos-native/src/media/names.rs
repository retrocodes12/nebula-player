//! The TV's descriptions of a picture and of a sound track, in a few words.
use serde_json::Value;

/// The picture in a few words, from what the TV says about it: size, frame rate, HDR kind, bit rate.
pub(super) fn video_name(info: &Value) -> Option<String> {
    let (w, h) = (info["width"].as_i64().or(info["video"]["width"].as_i64())?, info["height"].as_i64().or(info["video"]["height"].as_i64())?);
    let fps = info["frameRate"].as_f64().or(info["video"]["frameRate"].as_f64()).filter(|f| *f > 0.0).map(|f| format!("{} fps", (f * 100.0).round() / 100.0));
    let hdr = match info["hdrType"].as_str().or(info["video"]["hdrType"].as_str()).unwrap_or("").to_lowercase().as_str() {
        "" | "none" | "sdr" => None,
        "hdr10" => Some("HDR10".to_string()),
        "hlg" => Some("HLG".to_string()),
        "dolbyvision" | "dolby vision" | "dv" => Some("Dolby Vision".to_string()),
        other => Some(other.to_uppercase()),
    };
    let rate = info["bitRate"].as_f64().or(info["video"]["bitRate"].as_f64()).filter(|b| *b > 0.0).map(|b| format!("{:.1} Mb/s", b / 1_000_000.0));
    Some([Some(format!("{w}\u{d7}{h}")), fps, hdr, rate].into_iter().flatten().collect::<Vec<_>>().join(" · "))
}

/// A sound track's short name from what the TV says about it: language, codec, channels.
pub(super) fn audio_name(track: &Value) -> String {
    let lang = track["language"].as_str().filter(|l| !l.is_empty() && *l != "und" && *l != "(null)").map(|l| l.to_uppercase());
    let codec = match track["codec"].as_str().unwrap_or("").to_lowercase().as_str() {
        "aac" => "AAC".to_string(),
        "ac3" | "ac-3" => "Dolby Digital".to_string(),
        "eac3" | "ec-3" | "e-ac-3" => "Dolby Digital Plus".to_string(),
        "dts" => "DTS".to_string(),
        "truehd" => "Dolby TrueHD".to_string(),
        other => other.to_uppercase(),
    };
    let channels = match track["channels"].as_i64() {
        Some(1) => "mono".to_string(),
        Some(2) => "stereo".to_string(),
        Some(6) => "5.1".to_string(),
        Some(8) => "7.1".to_string(),
        Some(n) if n > 0 => format!("{n} ch"),
        _ => String::new(),
    };
    [lang.unwrap_or_default(), codec, channels].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
}
