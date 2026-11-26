//! What the television's frame-fed player is told: the options a stream is
//! loaded with, and the few words that go with every frame handed over.
use crate::dash::Info;
use serde_json::json;

/// The frame rate as a fraction, from the time between two pictures (nanoseconds).
pub fn fps_of(step_ns: u64) -> Option<(u32, u32)> {
    if step_ns == 0 {
        return None;
    }
    let fps = 1e9 / step_ns as f64;
    const KNOWN: [(u32, u32); 9] = [(24000, 1001), (24, 1), (25, 1), (30000, 1001), (30, 1), (48, 1), (50, 1), (60000, 1001), (60, 1)];
    let off = |k: &(u32, u32)| (k.0 as f64 / k.1 as f64 - fps).abs();
    let near = KNOWN.iter().copied().min_by(|a, b| off(a).total_cmp(&off(b)))?;
    // A rate nobody names is passed on as it was measured.
    Some(if off(&near) < fps * 0.0004 { near } else { ((fps * 1000.0).round() as u32, 1000) })
}

/// The options a stream of frames is loaded with. None when there is no picture this player takes.
pub fn load(app: &str, window: &str, info: &Info, fps: Option<(u32, u32)>) -> Option<String> {
    let (video, w, h) = info.video?;
    // Not held back at a decoding time: nothing would release it, and no picture would ever come.
    let mut es = json!({ "pauseAtDecodeTime": false, "ptsToDecode": 0, "seperatedPTS": true, "videoWidth": w, "videoHeight": h });
    if let Some((rate, scale)) = fps {
        (es["videoFpsValue"], es["videoFpsScale"]) = (json!(rate), json!(scale));
    }
    let mut contents = json!({ "codec": { "video": video }, "esInfo": es, "format": "RAW", "provider": app });
    if let Some((name, channels, rate, kind)) = info.audio {
        contents["codec"]["audio"] = json!(name);
        let khz = rate as f64 / 1000.0;
        match name {
            // Frames arrive each behind its own small header; kinds built on the plain one are announced as the plain one.
            "AAC" => contents["aacInfo"] = json!({ "channels": channels, "frequency": khz, "profile": if (1..=4).contains(&kind) { kind } else { 2 }, "format": "adts" }),
            "AC3 PLUS" => contents["ac3PlusInfo"] = json!({ "channels": channels, "frequency": khz }),
            _ => {}
        }
    }
    let fast = fps.is_some_and(|(rate, scale)| rate as f64 / scale as f64 > 31.0);
    let mut option = json!({
        "appId": app,
        "externalStreamingInfo": {
            "contents": contents,
            "streamQualityInfo": true,
            "streamQualityInfoNonFlushable": true,
            "streamQualityInfoCorruptedFrame": true,
            "audioSync": true,
            "restartStreaming": false,
            // No waiting for a filled buffer before the first picture; the queues are sized in bytes.
            "bufferingCtrInfo": { "bufferMaxLevel": 0, "bufferMinLevel": 0, "preBufferByte": 0, "qBufferLevelAudio": 0, "qBufferLevelVideo": 0,
                "srcBufferLevelAudio": { "minimum": 1, "maximum": 1_048_576 }, "srcBufferLevelVideo": { "minimum": 1, "maximum": 8_388_608 } }
        },
        "transmission": { "contentsType": "LIVE" },
        "needAudio": info.audio.is_some(),
        "queryPosition": false,
        "lowDelayMode": false,
        // The room asked for: never less than full HD, so a stream that grows keeps its decoder.
        "adaptiveStreaming": { "audioOnly": false, "maxWidth": w.max(1920), "maxHeight": h.max(1080), "maxFrameRate": if fast { 60 } else { 30 } }
    });
    if !window.is_empty() {
        option["windowId"] = json!(window);
    }
    Some(json!({ "args": [{ "mediaTransportType": "BUFFERSTREAM", "option": option }] }).to_string())
}

/// What goes with a frame: where its bytes are (in this program's own memory), how many, when it is
/// shown (nanoseconds), and which of the two streams it belongs to.
pub fn frame(data: &[u8], pts: u64, video: bool) -> String {
    format!("{{\"bufferAddr\":\"{:p}\",\"bufferSize\":{},\"pts\":{},\"esData\":{}}}", data.as_ptr(), data.len(), pts, if video { 1 } else { 2 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn a_frame_rate_is_named_from_the_time_between_pictures() {
        assert_eq!(fps_of(41_708_333), Some((24000, 1001)));
        assert_eq!(fps_of(41_666_666), Some((24, 1)));
        assert_eq!(fps_of(40_000_000), Some((25, 1)));
        assert_eq!(fps_of(33_366_666), Some((30000, 1001)));
        assert_eq!(fps_of(16_683_333), Some((60000, 1001)));
        assert_eq!(fps_of(66_666_666), Some((15000, 1000)));
        assert_eq!(fps_of(0), None);
    }

    #[test]
    fn the_load_says_what_both_streams_are() {
        let info = Info { video: Some(("H264", 1280, 720)), audio: Some(("AAC", 2, 48000, 2)) };
        let v: Value = serde_json::from_str(&load("app.id", "_Window_Id_3", &info, Some((24, 1))).unwrap()).unwrap();
        let o = &v["args"][0]["option"];
        assert_eq!(v["args"][0]["mediaTransportType"], "BUFFERSTREAM");
        assert_eq!((o["appId"].as_str(), o["windowId"].as_str(), o["needAudio"].as_bool()), (Some("app.id"), Some("_Window_Id_3"), Some(true)));
        let c = &o["externalStreamingInfo"]["contents"];
        assert_eq!((c["codec"]["video"].as_str(), c["codec"]["audio"].as_str(), c["format"].as_str()), (Some("H264"), Some("AAC"), Some("RAW")));
        assert_eq!((c["esInfo"]["videoWidth"].as_u64(), c["esInfo"]["videoFpsValue"].as_u64(), c["esInfo"]["pauseAtDecodeTime"].as_bool()), (Some(1280), Some(24), Some(false)));
        assert_eq!((c["aacInfo"]["frequency"].as_f64(), c["aacInfo"]["format"].as_str(), c["aacInfo"]["profile"].as_u64()), (Some(48.0), Some("adts"), Some(2)));
        assert_eq!((o["adaptiveStreaming"]["maxWidth"].as_u64(), o["adaptiveStreaming"]["maxFrameRate"].as_u64()), (Some(1920), Some(30)));
        // A stream with no picture is not for this player; one with no sound says so.
        assert!(load("a", "", &Info::default(), None).is_none());
        let silent: Value = serde_json::from_str(&load("a", "", &Info { video: Some(("H265", 3840, 2160)), audio: None }, Some((60, 1))).unwrap()).unwrap();
        let o = &silent["args"][0]["option"];
        assert_eq!((o["needAudio"].as_bool(), o["adaptiveStreaming"]["maxHeight"].as_u64(), o["adaptiveStreaming"]["maxFrameRate"].as_u64(), o.get("windowId")), (Some(false), Some(2160), Some(60), None));
    }

    #[test]
    fn a_frame_is_handed_over_by_its_place_in_memory() {
        let data = [1u8, 2, 3];
        let v: Value = serde_json::from_str(&frame(&data, 1_500_000_000, false)).unwrap();
        assert_eq!((v["bufferSize"].as_u64(), v["pts"].as_u64(), v["esData"].as_u64()), (Some(3), Some(1_500_000_000), Some(2)));
        assert_eq!(usize::from_str_radix(v["bufferAddr"].as_str().unwrap().trim_start_matches("0x"), 16).unwrap(), data.as_ptr() as usize);
    }
}
