//! What the program was started with: flags on a computer, one JSON argument on a television.
use crate::ui::Button;
use serde_json::Value;

#[derive(Default)]
pub struct Opts {
    pub addons: Vec<String>,
    pub bench: bool,
    pub exit: bool,
    pub hud: bool,
    pub selftest: bool,
    pub shot: Option<String>,
    pub shot_after: f64,
    pub size: Option<(i32, i32)>,
    pub report: Option<String>,
    pub out: Option<String>,
    pub rows: usize,
    /// Titles kept per row (0 = all the add-on sends). The web player's Home shows 15.
    pub cards: usize,
    /// Draw at this size on the whole screen instead of the usual 1920x1080.
    pub full: Option<(i32, i32)>,
    /// Presses per sideways bench scene (0 = the usual counts).
    pub moves: u32,
    /// Play this address at once (a playback test).
    pub play: Option<String>,
    /// A title the TV's home app (Shelf) sends to play: `{type, id, name, poster, background}`.
    pub title: Option<Value>,
    /// Write nothing to the account (a test on someone's real account).
    pub readonly: bool,
    /// DASH streams are joined into one stream for the TV's own reader instead of fed frame by frame.
    pub joined: bool,
    /// Development: hold this address in the download-ahead engine and print its local address and progress.
    pub ahead: Option<String>,
    /// Development: make this DASH address (keys after "#clearkey=") into a local stream and print its address.
    pub dash: Option<String>,
    /// Development: read a file's own subtitles and chapters, print them, and stop.
    pub inner: Option<String>,
    /// Development: pass an HLS stream through the app's relay and print its loopback address.
    pub relay: Option<String>,
    /// With `dash`: play it the frame-fed way instead of joining it.
    pub frames: bool,
    /// Open the sign-in screen at launch.
    pub signin: bool,
    /// Development: note this progress for the account and exit.
    pub note: Option<String>,
    /// Presses, waits and screenshots to run by themselves: "wait:4,ok,shot:/tmp/a.png,down".
    pub script: Vec<Step>,
}

pub enum Step {
    Wait(f64),
    Press(Button),
    Shot(String),
    /// The pointer goes to (x, y) in 1080p units: "move:960x540".
    Move(f32, f32),
    /// The pointer goes there and clicks: "click:960x540".
    Click(f32, f32),
    /// Wheel steps, positive = up: "wheel:-2".
    Wheel(i32),
}

fn parse_size(v: &str) -> Option<(i32, i32)> {
    let (w, h) = v.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn parse_script(v: &str) -> Vec<Step> {
    v.split(',')
        .filter_map(|part| {
            let part = part.trim();
            Some(match part.split_once(':') {
                Some(("wait", secs)) => Step::Wait(secs.parse().ok()?),
                Some(("shot", path)) => Step::Shot(path.to_string()),
                Some(("move", at)) => parse_size(at).map(|(x, y)| Step::Move(x as f32, y as f32))?,
                Some(("click", at)) => parse_size(at).map(|(x, y)| Step::Click(x as f32, y as f32))?,
                Some(("wheel", n)) => Step::Wheel(n.parse().ok()?),
                _ => Step::Press(match part {
                    "left" => Button::Left,
                    "right" => Button::Right,
                    "up" => Button::Up,
                    "down" => Button::Down,
                    "ok" => Button::Ok,
                    "back" => Button::Back,
                    _ => return None,
                }),
            })
        })
        .collect()
}

pub fn parse_args() -> Opts {
    let mut o = Opts { shot_after: 6.0, rows: 24, ..Opts::default() };
    let mut args = std::env::args().skip(1);
    let number = |v: Option<String>| v.and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    while let Some(a) = args.next() {
        // webOS hands a native app its launch parameters as one JSON argument.
        if a.starts_with('{') {
            if let Ok(v) = serde_json::from_str::<Value>(&a) {
                o.bench |= v["bench"].as_bool().unwrap_or(false);
                o.hud |= v["hud"].as_bool().unwrap_or(false);
                o.exit |= v["exit"].as_bool().unwrap_or(false);
                o.readonly |= v["readonly"].as_bool().unwrap_or(false);
                o.joined |= v["joined"].as_bool().unwrap_or(false);
                o.addons.extend(v["addon"].as_str().map(str::to_string));
                o.report = v["report"].as_str().map(str::to_string).or(o.report);
                o.play = v["play"].as_str().map(str::to_string).or(o.play);
                o.title = Some(v["play"].clone()).filter(|p| p["id"].as_str().is_some_and(|i| !i.is_empty())).or(o.title);
                o.rows = v["rows"].as_u64().map_or(o.rows, |n| n as usize);
                o.cards = v["cards"].as_u64().map_or(o.cards, |n| n as usize);
                o.moves = v["moves"].as_u64().map_or(o.moves, |n| n as u32);
                o.full = v["full"].as_str().and_then(parse_size).or(o.full);
                o.script.extend(v["script"].as_str().map(parse_script).unwrap_or_default());
            }
            continue;
        }
        match a.as_str() {
            "--bench" => o.bench = true,
            "--exit" => o.exit = true,
            "--hud" => o.hud = true,
            "--selftest" => o.selftest = true,
            "--addon" => o.addons.extend(args.next()),
            "--report" => o.report = args.next(),
            "--out" => o.out = args.next(),
            "--shot" => o.shot = args.next(),
            "--shot-after" => o.shot_after = args.next().and_then(|v| v.parse().ok()).unwrap_or(6.0),
            "--rows" => o.rows = number(args.next()).max(1),
            "--signin" => o.signin = true,
            "--dash" => o.dash = args.next(),
            "--inner" => o.inner = args.next(),
            "--relay" => o.relay = args.next(),
            "--fed" => (o.dash, o.frames) = (args.next(), true),
            "--ahead" => o.ahead = args.next(),
            "--readonly" => o.readonly = true,
            "--joined" => o.joined = true,
            "--note" => o.note = args.next(),
            "--cards" => o.cards = number(args.next()),
            "--moves" => o.moves = number(args.next()) as u32,
            "--size" => o.size = args.next().and_then(|v| parse_size(&v)),
            "--full" => o.full = args.next().and_then(|v| parse_size(&v)),
            "--play" => o.play = args.next(),
            "--script" => o.script.extend(args.next().map(|v| parse_script(&v)).unwrap_or_default()),
            _ => {}
        }
    }
    o
}

