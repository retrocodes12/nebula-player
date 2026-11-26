//! Video playback through the television's own media server: the app hands
//! over an address, the TV fetches, demuxes and decodes it on its hardware and
//! shows the picture on a layer under the app's window (the app leaves that
//! part of its window transparent). The media server is reached over the
//! service bus, which also reports the position, the length, the end and
//! errors; where the bus will not have us, a plainer library is used that plays
//! but reports nothing. Everything is looked up at run time, so the same
//! binary starts on a computer, where there is no such player.
mod fed;

use crate::luna::Bus;
use serde_json::{json, Value};
use std::ffi::{c_char, c_int, c_long, c_void, CStr, CString};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::OnceLock;

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

#[repr(C)]
struct Rect {
    x: c_int,
    y: c_int,
    w: c_int,
    h: c_int,
}

/// `kMedia` in the TV's `AudioStreamClass`.
const AUDIO_CLASS_MEDIA: c_int = 1;
/// `SDL_WEBOS_EXPORED_WINDOW_TYPE_VIDEO`.
const EXPORT_VIDEO: c_int = 0;
const SERVER: &str = "luna://com.webos.media";

type Create = unsafe extern "C" fn() -> *mut c_void;
type Load = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *const c_char) -> c_int;
type Simple = unsafe extern "C" fn(*mut c_void) -> c_int;
type Seek = unsafe extern "C" fn(*mut c_void, c_long) -> c_int;
type ExportCreate = unsafe extern "C" fn(c_int) -> *const c_char;
type ExportSet = unsafe extern "C" fn(*const c_char, *const Rect, *const Rect) -> c_int;
type ExportDestroy = unsafe extern "C" fn(*const c_char);

#[derive(Debug, PartialEq)]
pub enum Event {
    /// The stream is open and ready to play.
    Loaded,
    /// Its length in milliseconds.
    Duration(i64),
    /// Where playback is, in milliseconds.
    Time(i64),
    Playing,
    Paused,
    Buffering(bool),
    /// The sound tracks the stream carries, as short names ("English · E-AC-3 5.1").
    AudioTracks(Vec<String>),
    /// The subtitle tracks inside the file, as the TV names them.
    TextTracks(Vec<String>),
    /// How many milliseconds the TV itself holds ahead of the picture.
    Buffered(i64),
    /// What the picture is ("3840×2160 · 24 fps · Dolby Vision").
    Video(String),
    /// What the file is ("MKV").
    Container(String),
    Ended,
    Failed(String),
}

/// What one message from the media server means. A message is an object with
/// one telling key ("currentTime", "sourceInfo", "endOfStream", "error"…).
pub fn events_of(msg: &str) -> Vec<Event> {
    let Ok(v) = serde_json::from_str::<Value>(msg) else { return Vec::new() };
    let mut out = Vec::new();
    if v["returnValue"].as_bool() == Some(false) {
        out.push(Event::Failed(v["errorText"].as_str().unwrap_or("the TV refused").to_string()));
    }
    if let Some(e) = v.get("error") {
        let code = e["errorCode"].as_i64().map(|c| format!(" ({c})")).unwrap_or_default();
        out.push(Event::Failed(format!("{}{code}", e["errorText"].as_str().unwrap_or("the stream could not be played"))));
    }
    if v.get("loadCompleted").is_some() {
        out.push(Event::Loaded);
    }
    if let Some(info) = v.get("sourceInfo") {
        let found = info["duration"].as_i64().or_else(|| info["programInfo"][0]["duration"].as_i64()).or_else(|| info["programs"][0]["duration"].as_i64());
        out.extend(found.filter(|d| *d > 0).map(Event::Duration));
        let tracks: Vec<String> = info["programInfo"][0]["audioTrackInfo"].as_array().into_iter().flatten().map(audio_name).collect();
        if !tracks.is_empty() {
            out.push(Event::AudioTracks(tracks));
        }
        let texts: Vec<String> = info["programInfo"][0]["subtitleTrackInfo"].as_array().into_iter().flatten().enumerate().map(|(i, t)| t["language"].as_str().filter(|l| !l.is_empty() && *l != "und" && *l != "(null)").map_or_else(|| format!("Track {}", i + 1), str::to_string)).collect();
        if !texts.is_empty() {
            out.push(Event::TextTracks(texts));
        }
        out.extend(info["container"].as_str().filter(|c| !c.is_empty()).map(|c| Event::Container(c.to_uppercase())));
    }
    if let Some(left) = v["bufferRange"]["remainingTime"].as_f64() {
        out.push(Event::Buffered((left * 1000.0) as i64));
    }
    if let Some(info) = v.get("videoInfo") {
        out.extend(video_name(info).map(Event::Video));
    }
    if let Some(t) = v.get("currentTime") {
        out.extend(t.as_i64().or_else(|| t["currentTime"].as_i64()).map(Event::Time));
    }
    for (key, event) in [("playing", Event::Playing), ("paused", Event::Paused), ("bufferingStart", Event::Buffering(true)), ("bufferingEnd", Event::Buffering(false)), ("endOfStream", Event::Ended)] {
        if v.get(key).is_some() {
            out.push(event);
        }
    }
    out
}

/// The picture in a few words, from what the TV says about it: size, frame rate, HDR kind, bit rate.
fn video_name(info: &Value) -> Option<String> {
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
fn audio_name(track: &Value) -> String {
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

unsafe fn symbol<T: Copy>(lib: *mut c_void, name: &str) -> Result<T, String> {
    let c = CString::new(name).unwrap();
    let p = dlsym(lib, c.as_ptr());
    if p.is_null() {
        return Err(format!("this TV has no {name}"));
    }
    Ok(std::mem::transmute_copy::<*mut c_void, T>(&p))
}

/// This app's id on the TV: the name of the folder the program was started from.
pub fn app_id() -> String {
    std::env::current_exe().ok().and_then(|p| p.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned())).unwrap_or_else(|| "com.nebula.player.native".into())
}

/// The app's one connection to the bus, made at the first playback. The name
/// has to be one the TV lets a media client carry.
fn bus() -> Option<&'static Bus> {
    static BUS: OnceLock<Option<Bus>> = OnceLock::new();
    BUS.get_or_init(|| match Bus::open(&format!("com.webos.media.client.nebula{}", std::process::id())) {
        Ok(bus) => Some(bus),
        Err(why) => {
            crate::log(&format!("media: no events, {why}"));
            None
        }
    })
    .as_ref()
}

struct Plain {
    handle: *mut c_void,
    play: Simple,
    pause: Simple,
    seek: Seek,
    unload: Simple,
    destroy: Simple,
}

/// A stand-in for development on a computer (`NEBULA_FAKE_PLAYER=1`): a 14:47 film whose clock runs.
struct Fake {
    at: std::time::Instant,
    pos: i64,
    paused: bool,
    told: bool,
    /// Its length: 14:47, or the seconds `NEBULA_FAKE_PLAYER` names.
    dur: i64,
    ended: bool,
    /// It failed as a dropped connection would (`NEBULA_FAKE_DROPS=s,s`: the seconds, one drop each, over all opens).
    dead: bool,
}

/// Drops the stand-in has made so far, over every time it was opened.
static FAKE_DROPPED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The second of the stand-in's next drop, if `NEBULA_FAKE_DROPS` asks for another.
fn next_fake_drop() -> Option<i64> {
    let list: Vec<i64> = std::env::var("NEBULA_FAKE_DROPS").ok()?.split(',').filter_map(|v| v.trim().parse().ok()).collect();
    list.get(FAKE_DROPPED.load(std::sync::atomic::Ordering::Relaxed)).map(|s| s * 1000)
}

enum Kind {
    Fake(Fake),
    /// Over the bus: `id` arrives with the answer to the load.
    Bus { bus: &'static Bus, tx: Sender<String>, rx: Receiver<String>, id: Option<String>, seen: Vec<String>, wordy: u32 },
    Plain(Plain),
    /// A DASH stream handed to the TV's decoders frame by frame.
    Fed(crate::fed::Fed),
}

pub struct Player {
    kind: Kind,
    url: String,
    window_id: CString,
    export_destroy: ExportDestroy,
    /// For a fed stream: how the picture's place is told again once the TV has loaded it.
    place: Option<(ExportSet, i32, i32)>,
}

/// Opens `url` with the plainer library: it plays, but reports nothing back.
unsafe fn open_plain(url: &str, option: &Value) -> Result<Plain, String> {
    let lib = dlopen(c"libumedia_api_c.so.1".as_ptr(), 2);
    if lib.is_null() {
        let why = dlerror();
        return Err(format!("no media player on this device ({})", if why.is_null() { String::new() } else { CStr::from_ptr(why).to_string_lossy().into_owned() }));
    }
    let (create, load): (Create, Load) = (symbol(lib, "uMediaClientCreate")?, symbol(lib, "uMediaClientLoad")?);
    let handle = create();
    if handle.is_null() {
        return Err("the TV's media player did not start".into());
    }
    let plain = Plain { handle, play: symbol(lib, "uMediaClientPlay")?, pause: symbol(lib, "uMediaClientPause")?, seek: symbol(lib, "uMediaClientSeek")?, unload: symbol(lib, "uMediaClientUnload")?, destroy: symbol(lib, "uMediaClientDestroy")? };
    let (c_url, c_payload) = (CString::new(url).map_err(|_| "bad address")?, CString::new(option.to_string()).unwrap());
    crate::log(&format!("media: plain load -> {}", load(handle, c_url.as_ptr(), AUDIO_CLASS_MEDIA, c_payload.as_ptr())));
    Ok(plain)
}

impl Player {
    /// Starts loading `url`. The picture will fill `screen` (width, height).
    pub fn open(url: &str, screen: (i32, i32), start_ms: Option<i64>) -> Result<Player, String> {
        if std::env::var_os("NEBULA_FAKE_PLAYER").is_some() {
            unsafe extern "C" fn nothing(_: *const c_char) {}
            return Ok(Player { kind: Kind::Fake(Fake { at: std::time::Instant::now(), pos: start_ms.unwrap_or(0), paused: false, told: false, dur: std::env::var("NEBULA_FAKE_PLAYER").ok().and_then(|v| v.parse::<i64>().ok()).filter(|s| *s > 1).map_or(887_000, |s| s * 1000), ended: false, dead: false }), url: url.to_string(), window_id: CString::default(), export_destroy: nothing, place: None });
        }
        unsafe {
            // The video layer belongs to the window system: SDL's webOS build hands out its id.
            let sdl = std::ptr::null_mut();
            let export_create: ExportCreate = symbol(sdl, "SDL_webOSCreateExportedWindow").map_err(|_| "no media player on this device".to_string())?;
            let export_set: ExportSet = symbol(sdl, "SDL_webOSSetExportedWindow")?;
            let export_destroy: ExportDestroy = symbol(sdl, "SDL_webOSDestroyExportedWindow")?;
            let id = export_create(EXPORT_VIDEO);
            if id.is_null() {
                return Err("the TV gave no video layer".into());
            }
            let window_id = CStr::from_ptr(id).to_owned();
            // A place to go on from goes with the load: the TV then starts there instead of reading the start first.
            let mut option = json!({ "option": { "appId": app_id(), "windowId": window_id.to_string_lossy() } });
            if let Some(ms) = start_ms.filter(|ms| *ms > 0) {
                option["option"]["transmission"] = json!({ "playTime": { "start": ms } });
            }
            let kind = match bus() {
                Some(bus) => {
                    let (tx, rx) = channel();
                    bus.call(&format!("{SERVER}/load"), &json!({ "uri": url, "type": "media", "payload": option }).to_string(), &tx, false);
                    crate::log("media: load sent over the bus");
                    Kind::Bus { bus, tx, rx, id: None, seen: Vec::new(), wordy: if url.contains("/d/") { 70 } else { 0 } }
                }
                None => match open_plain(url, &option) {
                    Ok(plain) => Kind::Plain(plain),
                    Err(why) => {
                        export_destroy(window_id.as_ptr());
                        return Err(why);
                    }
                },
            };
            let player = Player { kind, url: url.to_string(), window_id, export_destroy, place: Some((export_set, screen.0, screen.1)) };
            player.put_in_place();
            Ok(player)
        }
    }

    /// Whether the TV reports position, length, end and errors for this playback.
    pub fn reports(&self) -> bool {
        !matches!(self.kind, Kind::Plain(_))
    }

    /// Switches to another sound track (its place in the list the TV gave).
    pub fn select_audio(&self, index: usize) {
        self.send("selectTrack", json!({ "type": "audio", "index": index }));
    }

    /// Shows a subtitle track of the file itself (its place in the list the TV gave), or none.
    pub fn select_text(&self, index: Option<usize>) {
        match index {
            Some(i) => self.send("selectTrack", json!({ "type": "text", "index": i })),
            None => self.send("setSubtitleEnable", json!({ "enable": false })),
        }
    }

    /// Plays faster or slower (1.0 = as made).
    pub fn set_rate(&mut self, rate: f64) {
        if let Kind::Fed(f) = &self.kind {
            return f.set_rate(rate);
        }
        if let Kind::Bus { wordy, .. } = &mut self.kind {
            *wordy = 30;
        }
        crate::log(&format!("media> setPlayRate {rate}"));
        self.send("setPlayRate", json!({ "playRate": rate, "audioOutput": true }));
    }

    fn send(&self, method: &str, extra: Value) {
        if let Kind::Bus { bus, tx, id: Some(id), .. } = &self.kind {
            let mut body = json!({ "mediaId": id });
            if let (Some(b), Some(e)) = (body.as_object_mut(), extra.as_object()) {
                b.extend(e.clone());
            }
            bus.call(&format!("{SERVER}/{method}"), &body.to_string(), tx, false);
        }
    }

    fn option(&self) -> Value {
        json!({ "option": { "appId": app_id(), "windowId": self.window_id.to_string_lossy() } })
    }

    /// What happened since the last call. The stream is started as soon as it has loaded.
    pub fn poll(&mut self) -> Vec<Event> {
        if let Kind::Fed(f) = &mut self.kind {
            let events = f.poll();
            // The picture's place is told again once the TV has loaded the stream.
            if events.contains(&Event::Loaded) {
                self.put_in_place();
            }
            return events;
        }
        let mut out = Vec::new();
        let mut start = false;
        let mut refused = false;
        if let Kind::Fake(f) = &mut self.kind {
            let step = f.at.elapsed().as_millis() as i64;
            f.at = std::time::Instant::now();
            if !f.told {
                f.told = true;
                out.extend([Event::Loaded, Event::Duration(f.dur), Event::AudioTracks(vec!["EN · Dolby Digital Plus · 5.1".into(), "ML · AAC · stereo".into()]), Event::Video("3840\u{d7}2160 · 23.98 fps · Dolby Vision · 18.4 Mb/s".into()), Event::Container("MKV".into()), Event::Playing]);
            }
            if !f.paused && !f.ended && !f.dead {
                f.pos = (f.pos + step).min(f.dur);
            }
            if !f.dead && next_fake_drop().is_some_and(|at| f.pos >= at) {
                f.dead = true;
                FAKE_DROPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                // `NEBULA_FAKE_DROP_AS=end`: told as the TV tells a connection closed early, an end of stream.
                out.push(if std::env::var("NEBULA_FAKE_DROP_AS").is_ok_and(|v| v == "end") { Event::Ended } else { Event::Failed("the connection dropped (stand-in)".into()) });
                return out;
            }
            if f.dead {
                return out;
            }
            out.push(Event::Time(f.pos));
            if f.pos >= f.dur && !f.ended {
                f.ended = true;
                out.push(Event::Ended);
            }
        }
        if let Kind::Bus { bus, tx, rx, id, seen, wordy } = &mut self.kind {
            while let Ok(msg) = rx.try_recv() {
                let parsed: Value = serde_json::from_str(&msg).unwrap_or(Value::Null);
                // The first message of each kind goes to the log: this is how the TV's dialect is learned.
                let kind = parsed.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>().join("+")).unwrap_or_default();
                // After a change of speed the next messages are logged too (never one that carries an address).
                if !seen.contains(&kind) || (*wordy > 0 && !msg.contains("http")) {
                    crate::log(&format!("media< {}", msg.chars().take(400).collect::<String>()));
                    *wordy = wordy.saturating_sub(1);
                    if !seen.contains(&kind) {
                        seen.push(kind);
                    }
                }
                if id.is_none() {
                    if let Some(got) = parsed["mediaId"].as_str() {
                        *id = Some(got.to_string());
                        bus.call(&format!("{SERVER}/subscribe"), &json!({ "mediaId": got }).to_string(), tx, true);
                    }
                }
                // The bus let us on but the media server will not take our load: play the plain way.
                if id.is_none() && parsed["returnValue"].as_bool() == Some(false) {
                    refused = true;
                    break;
                }
                for e in events_of(&msg) {
                    start |= e == Event::Loaded;
                    out.push(e);
                }
            }
        }
        if refused {
            match unsafe { open_plain(&self.url, &self.option()) } {
                Ok(plain) => self.kind = Kind::Plain(plain),
                Err(why) => out.push(Event::Failed(why)),
            }
        }
        if start {
            self.play();
        }
        out
    }

    pub fn play(&mut self) {
        if let Kind::Fake(f) = &mut self.kind {
            f.paused = false;
        }
        match &self.kind {
            Kind::Fake(_) => {}
            Kind::Fed(f) => f.play(),
            Kind::Bus { .. } => self.send("play", json!({})),
            Kind::Plain(p) => crate::log(&format!("media: play -> {}", unsafe { (p.play)(p.handle) })),
        }
    }

    pub fn pause(&mut self) {
        if let Kind::Fake(f) = &mut self.kind {
            f.paused = true;
        }
        match &self.kind {
            Kind::Fake(_) => {}
            Kind::Fed(f) => f.pause(),
            Kind::Bus { .. } => self.send("pause", json!({})),
            Kind::Plain(p) => crate::log(&format!("media: pause -> {}", unsafe { (p.pause)(p.handle) })),
        }
    }

    pub fn seek(&mut self, ms: i64) {
        if let Kind::Fake(f) = &mut self.kind {
            f.pos = ms;
        }
        match &self.kind {
            Kind::Fake(_) => {}
            Kind::Fed(f) => f.seek(ms),
            Kind::Bus { .. } => self.send("seek", json!({ "position": ms })),
            Kind::Plain(p) => crate::log(&format!("media: seek {ms} -> {}", unsafe { (p.seek)(p.handle, ms as c_long) })),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        match &self.kind {
            Kind::Fake(_) => return,
            // The decoders are given back before the layer they draw on is.
            Kind::Fed(f) => f.close(),
            Kind::Bus { .. } => self.send("unload", json!({})),
            Kind::Plain(p) => unsafe {
                (p.unload)(p.handle);
                (p.destroy)(p.handle);
            },
        }
        unsafe { (self.export_destroy)(self.window_id.as_ptr()) }
    }
}

#[cfg(test)]
mod tests {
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
}
