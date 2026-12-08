//! Nebula Player, drawn natively: no browser, the GPU draws every frame and the
//! television's own decoder plays the video. For LG webOS televisions; it also
//! runs on a computer for development (everything but playback).
mod account;
mod addon;
mod addonlist;
mod addons;
mod ahead;
mod app;
mod badges;
mod bench;
mod boot;
mod card;
mod catalog;
mod compat;
mod dash;
mod detail;
mod devrun;
mod discover;
mod fallback;
mod fed;
mod friends;
mod gl;
mod glyph;
mod grid;
mod guide;
mod home;
mod images;
mod inner;
mod keys;
mod library;
mod log;
pub use log::log;
mod luna;
mod media;
mod mylist;
mod nprofile;
mod opts;
mod pick;
mod party;
mod pc;
mod person;
mod pics;
mod play;
mod prefs;
mod profiles;
mod player;
mod point;
mod progress;
mod rail;
mod ratings;
mod release;
mod render;
mod sdl;
mod search;
mod seekr;
mod selftest;
mod settings;
mod sheet;
mod signin;
mod skip;
mod streams;
mod subs;
mod support;
mod text;
mod theme;
mod svg;
mod vicon;
mod track;
mod ui;
mod update;
mod who;
mod who_pics;

use app::App;
use bench::Bench;
use home::Home;
use opts::Step;
use render::{Renderer, WHITE};
use serde_json::json;
use std::collections::VecDeque;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};
use ui::{Button, Services};

/// A line for the log: the terminal when there is one, and `log.txt` beside the
/// program (on a television nothing else can be read afterwards).

fn rss_mb() -> f64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let kb = status.lines().find(|l| l.starts_with("VmRSS:")).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<f64>().ok());
    (kb.unwrap_or(0.0) / 102.4).round() / 10.0
}

/// When things first happened, in milliseconds since the program started.
#[derive(Default)]
struct Marks {
    first_frame: Option<f64>,
    first_row: Option<f64>,
    posters: Option<f64>,
}

/// A dark panel of fixed-width lines: centred on `x`, or `-x` from the right edge.
fn panel(r: &mut Renderer, t: &mut text::Text, x: f32, y: f32, s: f32, lines: &[String]) {
    let px = (16.0 * s).round().max(8.0) as u16;
    let w = lines.iter().map(|l| t.width(text::MONO, px, l)).fold(0.0, f32::max) + 36.0 * s;
    let h = lines.len() as f32 * 26.0 * s + 26.0 * s;
    let x = if x < 0.0 { r.w + x - w } else { x - w / 2.0 };
    r.rrect(x, y, w, h, 12.0 * s, [0, 0, 0, 215]);
    r.ring(x, y, w, h, 12.0 * s, 1.0, [255, 255, 255, 40]);
    for (i, l) in lines.iter().enumerate() {
        t.draw(r, text::MONO, px, x + 18.0 * s, y + (34.0 + 26.0 * i as f32) * s, l, WHITE);
    }
}

fn save_shot(r: &mut Renderer, path: &str) {
    let (w, h, rgb) = r.read_pixels();
    if let Err(e) = image::save_buffer(path, &rgb, w, h, image::ExtendedColorType::Rgb8) {
        eprintln!("nebula-native: screenshot: {e}");
    }
}

/// How long OK is held down to open the lit thing's actions (the web player's hold on a card).
const HOLD_SECS: f64 = 0.48;

fn main() {
    let t0 = Instant::now();
    let opts = opts::parse_args();
    account::set_read_only(opts.readonly);
    fed::set_joined(opts.joined);
    if let Some(spec) = &opts.note {
        // A development check of the save path: "kind:id:pos:dur" is noted for the signed-in account, then the program ends.
        let part: Vec<&str> = spec.rsplitn(3, ':').collect();
        let (dur, pos, head) = (part[0].parse::<f64>().unwrap_or(0.0), part.get(1).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0), part.get(2).copied().unwrap_or(""));
        let (kind, id) = head.split_once(':').unwrap_or(("movie", head));
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).user_agent("Nebula").build().into();
        let shared = progress::Shared::default();
        progress::note(&agent, &shared, &progress::Watch { kind: kind.into(), id: id.into(), name: "Save test".into(), ..Default::default() }, pos, dur);
        std::thread::sleep(Duration::from_secs(6));
        println!("local copy: {}", shared.lock().map(|d| d.to_string()).unwrap_or_default());
        return;
    }
    if let Some(url) = &opts.ahead {
        devrun::ahead(url);
    }
    if let Some(url) = &opts.relay {
        devrun::relay(url);
    }
    if let Some(url) = &opts.inner {
        devrun::inner(url);
    }
    if let Some(url) = &opts.dash {
        devrun::dash(url, opts.frames);
    }
    if opts.selftest {
        std::process::exit(selftest::run(opts.addons.first().map_or(boot::DEFAULT_ADDON, |a| a.as_str())));
    }
    let fail = |e: String| -> ! {
        log(&e);
        std::process::exit(1)
    };
    let win = sdl::Window::open("Nebula", opts.size, opts.full).unwrap_or_else(|e| fail(e));
    let mut r = Renderer::new(win.w, win.h).unwrap_or_else(|e| fail(e));
    let mut text = text::Text::new(&mut r);
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).user_agent("Nebula").build().into();
    let loader = images::Loader::new(4, agent.clone());
    let (tx, mut rx) = channel();
    boot::start_load(&agent, &opts, tx);
    update::check(&agent);

    let s = win.h as f32 / 1080.0;
    let home = Home::new(win.h as f32, loader.pictures());
    // How subtitles look: this device's own choice when it has made one, else the account's (which arrives later).
    let own_style = std::fs::read(account::data_dir().join("sub_style.json")).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let styled = own_style.is_some();
    let sv = Services {
        agent: agent.clone(),
        loader,
        addons: Vec::new(),
        addons_in: false,
        progress: Default::default(),
        library: Default::default(),
        prefs: std::sync::Arc::new(std::sync::Mutex::new(prefs::load())),
        sub_style: std::sync::Arc::new(std::sync::Mutex::new(own_style.unwrap_or_default())),
        profiles: Default::default(),
        party: Default::default(),
        engine: ahead::Engine::start().map(std::sync::Arc::new),
        s,
        w: win.w as f32,
        h: win.h as f32,
        now: 0.0,
        frame: 0,
    };
    let mut app = App::new(sv, home);
    app.hold = account::load_creds().is_some() && !opts.bench && opts.play.is_none() && opts.title.is_none() && account::device("who_ask") != "0";
    app.home.message = "Loading your add-ons…".into();
    // A television nobody has signed in on offers it once; Back passes.
    let fresh = opts.addons.is_empty() && account::load_creds().is_none() && !opts.bench && opts.script.is_empty() && opts.play.is_none();
    if opts.signin || fresh {
        app.push(Box::new(signin::SignIn::new(&app.sv)));
    }
    // Development: join a watch party by its code at launch (the code typed on the join page otherwise).
    if let Ok(code) = std::env::var("NEBULA_PARTY_JOIN") {
        app.push(Box::new(party::join::Join::joining(&code, &app.sv)));
    }
    if let Some(url) = &opts.play {
        app.push(Box::new(player::PlayerScreen::new(play::Play::bare("Playback test", url), &app.sv)));
    }
    if let Some(t) = &opts.title { // Shelf (the TV's home app) sends a title to play: its streams, the best one picked, Back to Shelf
        app.push(Box::new(streams::Streams::from_shelf(t, &app.sv)));
    }
    let gl_info = json!({ "vendor": gl::string(gl::VENDOR), "renderer": gl::string(gl::RENDERER), "version": gl::string(gl::VERSION) });
    let (mut bench, mut bench_on, mut hud) = (Bench::new(opts.moves), opts.bench, opts.hud);
    let (mut dirty, mut last_key, mut keys) = (true, 0, 0u32);
    let mut asked_who = false;
    let (mut marks, mut phases) = (Marks::default(), bench::phases::Phases::new());
    let mut ev = sdl::Event::new();
    let mut ptr = point::Pointer::default();
    // A held OK (see the frame loop): when it went down and whether it has repeated; a key-up has been seen from this
    // TV; the rest of a press that already became Hold is let go.
    let mut ok_down: Option<(f64, bool)> = None;
    let (mut ok_up_seen, mut ok_swallow) = (false, false);
    let mut last = Instant::now();
    let mut last_swap: Option<Instant> = None;
    let mut recent: VecDeque<(f32, f32)> = VecDeque::new();
    let mut reported = false;
    let mut results: Vec<String> = Vec::new();
    let mut shot = opts.shot.clone();
    let (mut step, mut step_at) = (0usize, 0.0f64);
    let frame_time = Duration::from_micros(16_667);

    while !app.quit {
        let tick = Instant::now();
        let now = (tick - t0).as_secs_f64();
        let dt = (tick - last).as_secs_f32().min(0.1);
        last = tick;

        // The remote. Red and green belong to the measuring tools on every screen.
        let mut pressed: Vec<Button> = Vec::new();
        // OK on something with actions waits: released before HOLD_SECS it is OK, still down then it is Hold. Down is
        // told by a key-up not having come (once this TV has sent one) or by the key's auto-repeat; a TV that sends
        // neither gets its OK after HOLD_SECS.
        if let Some((at, repeated)) = ok_down {
            if now - at >= HOLD_SECS && (repeated || ok_up_seen) {
                (ok_down, ok_swallow) = (None, true);
                pressed.push(Button::Hold);
            } else if now - at >= HOLD_SECS + 0.15 {
                ok_down = None;
                pressed.push(Button::Ok);
            }
        }
        let mut waited = false;
        loop {
            if !win.poll(&mut ev) {
                break;
            }
            if point::take(&ev, &win, &mut ptr, now) {
                continue;
            }
            match ev.kind() {
                sdl::EV_QUIT => app.quit = true,
                sdl::EV_WINDOW => dirty = true,
                sdl::EV_KEYDOWN => {
                    let (scancode, sym, repeat) = ev.key();
                    if !matches!(scancode, sdl::SCANCODE_CURSOR_SHOW | sdl::SCANCODE_CURSOR_HIDE) {
                        ptr.key_pressed();
                    }
                    (last_key, keys, dirty) = (scancode, keys + 1, true);
                    match sdl::button(scancode, sym) {
                        Button::Green if !repeat => hud = !hud,
                        Button::Red if !repeat && !bench.running() && app.on_home() => {
                            (bench, bench_on, reported) = (Bench::new(opts.moves), true, false);
                            results.clear();
                        }
                        Button::Red | Button::Green | Button::Other | Button::Hold => {}
                        Button::Ok if !repeat && !ptr.ok_key(now) => {}
                        Button::Ok if repeat && ok_down.is_some() => ok_down = ok_down.map(|(at, _)| (at, true)),
                        Button::Ok if repeat && ok_swallow => {}
                        Button::Ok if !repeat && app.holds() => (ok_down, ok_swallow) = (Some((now, false)), false),
                        b => pressed.push(b),
                    }
                }
                sdl::EV_KEYUP if ev.is_ok_up() => {
                    ok_up_seen = true;
                    ok_swallow = false;
                    if ok_down.take().is_some() {
                        pressed.push(Button::Ok);
                        dirty = true;
                    }
                }
                _ => {}
            }
        }
        // Presses, waits and screenshots that run by themselves.
        let mut shot_now: Option<String> = None;
        if step < opts.script.len() && now >= step_at {
            match &opts.script[step] {
                Step::Wait(secs) => step_at = now + secs,
                Step::Press(b) => {
                    pressed.push(*b);
                    step_at = now + 0.35;
                }
                Step::Shot(path) => shot_now = Some(path.clone()),
                Step::Move(x, y) => ptr.moved_to(x * s, y * s),
                Step::Click(x, y) => {
                    ptr.pressed(x * s, y * s, now);
                    step_at = now + 0.35;
                }
                Step::Wheel(n) => ptr.wheel += n,
            }
            step += 1;
            dirty = true;
            if step == opts.script.len() && opts.exit && shot.is_none() {
                app.quit = shot_now.is_none();
                waited = shot_now.is_some();
            }
        }
        for b in pressed {
            app.button(b, &mut r);
        }
        dirty |= app.pointer(&mut ptr, &mut r);

        while let Ok(msg) = rx.try_recv() {
            match msg {
                addon::Msg::Addon(a) => app.sv.addons.push(a),
                addon::Msg::Row(row) => app.home.add_row(row),
                addon::Msg::Progress(doc) => {
                    let resumable = account::continue_watching(&doc);
                    log(&format!("account: {} title(s) to continue", resumable.len()));
                    app.home.set_continue(&mut r, resumable);
                    if let (Ok(mut mine), Ok(v)) = (app.sv.progress.lock(), serde_json::from_str(&doc)) {
                        *mine = v;
                    }
                }
                addon::Msg::Library(doc) => {
                    if let (Ok(mut mine), Ok(v)) = (app.sv.library.lock(), serde_json::from_str(&doc)) {
                        *mine = v;
                    }
                }
                addon::Msg::Settings(doc) => prefs::arrived(&app.sv.prefs, &doc),
                addon::Msg::SubStyle(doc) => {
                    if let (false, Ok(mut mine), Ok(v)) = (styled, app.sv.sub_style.lock(), serde_json::from_str(&doc)) {
                        *mine = v;
                    }
                }
                addon::Msg::People(viewers, people) => {
                    let list = who::profiles(&viewers, &people, &account::load_creds().map(|c| c.name).unwrap_or_default());
                    // More than one profile: the launch asks who is watching, once, unless the viewer said to remember.
                    log(&format!("account: {} profile(s)", list.len()));
                    let ask = list.len() > 1 && !asked_who && !opts.bench && opts.play.is_none() && opts.title.is_none() && account::device("who_ask") != "0";
                    if let Ok(mut held) = app.sv.profiles.lock() {
                        *held = list;
                    }
                    if ask && app.on_home() {
                        app.push(Box::new(who::Who::new(&app.sv)));
                    }
                    (asked_who, app.hold) = (true, false);
                }
                addon::Msg::AddonsIn => app.sv.addons_in = true,
                addon::Msg::Done if app.home.row_count() == 0 => app.home.message = "Nothing to show. Check the connection.".into(),
                addon::Msg::Done => {}
                addon::Msg::Error(e) => {
                    log(&e);
                    app.home.message = e;
                }
            }
            dirty = true;
        }
        if bench_on && app.on_home() {
            if let Some(k) = bench.tick(now, app.home.ready(), app.home.row_count()) {
                app.home.press(k, &app.sv);
            }
            if bench.done && !reported {
                reported = true;
                let report = json!({
                    "app": "nebula-native", "version": env!("CARGO_PKG_VERSION"), "screen": [win.w, win.h], "vsync": win.vsync, "gl": gl_info,
                    "launch_ms": { "first_frame": marks.first_frame, "first_row": marks.first_row, "first_posters": marks.posters },
                    "rss_mb": rss_mb(), "rows": app.home.row_count(), "posters": app.home.poster_count(), "scenes": bench.report(),
                });
                let body = serde_json::to_string_pretty(&report).unwrap_or_default();
                println!("{body}");
                for path in [opts.out.clone(), Some("/tmp/nebula-native-bench.json".into())].into_iter().flatten() {
                    if std::fs::write(&path, &body).is_ok() {
                        break;
                    }
                }
                if let Some(url) = &opts.report {
                    let _ = agent.post(url).header("content-type", "application/json").send(body.as_str());
                }
                results = vec![format!("NATIVE  {}x{}  {}", win.w, win.h, gl::string(gl::RENDERER))];
                results.push(format!("launch: first frame {:.0} ms   first row {:.0} ms   posters {:.0} ms   memory {:.0} MB", marks.first_frame.unwrap_or(0.0), marks.first_row.unwrap_or(0.0), marks.posters.unwrap_or(0.0), rss_mb()));
                results.push(String::new());
                results.extend(bench.scenes.iter().map(bench::Scene::line));
                results.push(String::new());
                results.push("Red or 1 = run again    Green or 0 = live numbers    Back = leave".into());
                dirty = true;
            }
        }

        if app.reload {
            // Signed in: Home starts over from the account's add-ons.
            app.reload = false;
            app.rescan_guide();
            ratings::forget();
            app.home.reset(&mut r);
            app.sv.addons.clear();
            // Another profile may be watching now: its own history, list and settings.
            for doc in [&app.sv.progress, &app.sv.library] {
                if let Ok(mut d) = doc.lock() {
                    *d = serde_json::Value::Null;
                }
            }
            if let Ok(mut p) = app.sv.prefs.lock() {
                *p = prefs::load();
            }
            app.home.message = "Loading your add-ons…".into();
            let (tx, fresh_rx) = channel();
            rx = fresh_rx;
            boot::start_load(&agent, &opts, tx);
            dirty = true;
        }
        let moving = phases.time(0, || app.update(dt, now as f32)) || app.noticing();
        let changed = phases.time(1, || app.pump(&mut r, &mut text));
        let shot_due = shot.is_some() && if opts.bench { reported } else { now >= opts.shot_after };
        if dirty || changed || moving || hud || bench.wants_frames() || shot_due || shot_now.is_some() {
            let work0 = Instant::now();
            text.sync(&mut r);
            // A frame that meets new characters is painted twice: once to learn
            // them, once with them on the GPU. No frame ever shows text with holes.
            for _ in 0..3 {
                r.begin_clear(app.ground());
                let made = text.made;
                let ms = phases.time(2, || {
                    let t = Instant::now();
                    app.draw(&mut r, &mut text);
                    t.elapsed().as_secs_f32() * 1000.0
                });
                phases.painted(r.painted / (r.w * r.h) as f64);
                if ms > 30.0 && std::env::var_os("NEBULA_PHASES").is_some() {
                    log(&format!("phases: a draw took {ms:.0} ms, {} new glyphs", text.made - made));
                }
                if hud {
                    let mut gaps: Vec<f32> = recent.iter().map(|g| g.0).collect();
                    gaps.sort_by(|a, b| a.total_cmp(b));
                    let mean = gaps.iter().sum::<f32>() / gaps.len().max(1) as f32;
                    let work = recent.iter().map(|g| g.1).fold(0.0, f32::max);
                    let lines = vec![
                        format!("NATIVE {:>3.0} fps   gap p95 {:>5.1} ms   work max {:>5.2} ms", if mean > 0.0 { 1000.0 / mean } else { 0.0 }, bench::percentile(&gaps, 0.95), work),
                        format!("draws {}  quads {}  posters {}  memory {:.0} MB  key {} ({} presses)", r.calls, r.quads, app.home.poster_count(), rss_mb(), last_key, keys),
                    ];
                    panel(&mut r, &mut text, -24.0 * s, 24.0 * s, s, &lines);
                }
                if !results.is_empty() && !bench.running() && app.on_home() {
                    let mid = r.w / 2.0;
                    panel(&mut r, &mut text, mid, 300.0 * s, s, &results);
                }
                r.flush();
                if !text.pending() {
                    break;
                }
                text.sync(&mut r);
            }
            let work = work0.elapsed().as_secs_f32() * 1000.0;
            if let Some(path) = &shot_now {
                save_shot(&mut r, path);
                app.quit |= waited;
            }
            if shot_due {
                save_shot(&mut r, &shot.take().unwrap());
                app.quit |= opts.exit && opts.script.is_empty();
            }
            if !win.vsync {
                // No display to wait for (a software renderer): hold 60 a second ourselves.
                if let Some(p) = last_swap {
                    std::thread::sleep(frame_time.saturating_sub(p.elapsed()));
                }
            }
            win.swap();
            let shown = Instant::now();
            let gap = last_swap.map(|p| (shown - p).as_secs_f32() * 1000.0);
            last_swap = Some(shown);
            bench.frame(gap, work, moving);
            if let Some(g) = gap {
                recent.push_back((g, work));
                if recent.len() > 120 {
                    recent.pop_front();
                }
            }
            let ms = (shown - t0).as_secs_f64() * 1000.0;
            marks.first_frame.get_or_insert(ms);
            if app.home.row_count() > 0 {
                marks.first_row.get_or_insert(ms);
            }
            if app.home.ready() {
                marks.posters.get_or_insert(ms);
            }
            dirty = false;
        } else {
            // Nothing moves: sleep until the remote or a download wakes us.
            last_swap = None;
            if win.wait(&mut ev, 40) {
                if point::take(&ev, &win, &mut ptr, t0.elapsed().as_secs_f64()) {
                    // The next frame tells the screen; it redraws only if that changed something.
                } else if ev.kind() == sdl::EV_KEYDOWN {
                    let (scancode, sym, repeat) = ev.key();
                    if !matches!(scancode, sdl::SCANCODE_CURSOR_SHOW | sdl::SCANCODE_CURSOR_HIDE) {
                        ptr.key_pressed();
                    }
                    (last_key, keys, dirty) = (scancode, keys + 1, true);
                    match sdl::button(scancode, sym) {
                        Button::Green if !repeat => hud = !hud,
                        Button::Red | Button::Green | Button::Other | Button::Hold => {}
                        Button::Ok if !repeat && !ptr.ok_key(t0.elapsed().as_secs_f64()) => {}
                        Button::Ok if repeat && ok_down.is_some() => ok_down = ok_down.map(|(at, _)| (at, true)),
                        Button::Ok if repeat && ok_swallow => {}
                        Button::Ok if !repeat && app.holds() => (ok_down, ok_swallow) = (Some((t0.elapsed().as_secs_f64(), false)), false),
                        b => app.button(b, &mut r),
                    }
                } else if ev.kind() == sdl::EV_KEYUP && ev.is_ok_up() {
                    (ok_up_seen, ok_swallow) = (true, false);
                    if ok_down.take().is_some() {
                        app.button(Button::Ok, &mut r);
                        dirty = true;
                    }
                } else if ev.kind() == sdl::EV_QUIT {
                    app.quit = true;
                } else {
                    dirty = true;
                }
            }
        }
        if opts.exit && reported && shot.is_none() && opts.script.is_empty() {
            app.quit = true;
        }
    }
}
