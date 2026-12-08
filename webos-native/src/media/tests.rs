use super::*;

#[test]
fn the_media_servers_messages_become_events() {
    assert_eq!(events_of(r#"{"loadCompleted":{"mediaId":"_x"}}"#), [Event::Loaded]);
    assert_eq!(events_of(r#"{"currentTime":{"currentTime":61500,"mediaId":"_x"}}"#), [Event::Time(61500)]);
    assert_eq!(events_of(r#"{"currentTime":900}"#), [Event::Time(900)]);
    assert_eq!(events_of(r#"{"sourceInfo":{"container":"mp4","programInfo":[{"duration":30030}]}}"#), [Event::Duration(30030), Event::Container("MP4".into())]);
    assert_eq!(events_of(r#"{"videoInfo":{"width":3840,"height":2160,"frameRate":23.976,"hdrType":"dolbyVision","bitRate":18400000}}"#), [Event::Video("3840\u{d7}2160 · 23.98 fps · Dolby Vision · 18.4 Mb/s".into())]);
    assert_eq!(events_of(r#"{"sourceInfo":{"duration":5000}}"#), [Event::Duration(5000)]);
    let two = r#"{"sourceInfo":{"programInfo":[{"duration":9000,"audioTrackInfo":[{"codec":"eac3","channels":6,"language":"eng"},{"codec":"aac","channels":2,"language":"und"}]}]}}"#;
    assert_eq!(events_of(two), [Event::Duration(9000), Event::AudioTracks(vec!["ENG · Dolby Digital Plus · 5.1".into(), "AAC · stereo".into()])]);
    assert_eq!(events_of(r#"{"endOfStream":{"mediaId":"_x"}}"#), [Event::Ended]);
    assert_eq!(events_of(r#"{"bufferingStart":{}}"#), [Event::Buffering(true)]);
    assert_eq!(events_of(r#"{"paused":{}}"#), [Event::Paused]);
}

#[test]
fn refusals_and_errors_carry_their_reason() {
    assert_eq!(events_of(r#"{"returnValue":false,"errorText":"Denied"}"#), [Event::Failed("Denied".into())]);
    assert_eq!(events_of(r#"{"error":{"errorCode":101,"errorText":"network","mediaId":"_x"}}"#), [Event::Failed("network (101)".into())]);
    assert!(events_of(r#"{"returnValue":true,"mediaId":"_x"}"#).is_empty());
    assert!(events_of("not json").is_empty());
}
