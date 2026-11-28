//! Development runs without a window: a DASH stream made and played with
//! nothing drawn, so the engine can be judged on a computer.
use crate::media::{self, Event};
use crate::{ahead, dash};
use std::time::{Duration, Instant};

/// `--inner <address>`: reads a file's own index and its first text track's lines, and prints them.
pub fn inner(url: &str) -> ! {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into();
    let src = std::sync::Arc::new(crate::inner::Source { agent, url: url.to_string(), headers: Vec::new(), first: None });
    let Some(ix) = crate::inner::index(&src) else {
        eprintln!("inner: no index");
        std::process::exit(1)
    };
    println!("scale {} ns, chapters {:?}", ix.scale, ix.chapters);
    for t in &ix.tracks {
        println!("track {} {:?} {} {:?}: {} lines indexed", t.num, t.kind, t.lang, t.name, t.points.len());
    }
    let Some(t) = ix.tracks.first().cloned() else { std::process::exit(0) };
    if t.kind == crate::inner::mkv::Kind::Pgs {
        let mut sets = std::collections::BTreeMap::new();
        for i in 0..t.points.len() {
            let s = crate::inner::read_set(&src, &t, i);
            println!("set {i} at {} ms: {}", t.points[i].t * ix.scale / 1_000_000, s.as_ref().map_or("not read".to_string(), |s| format!("screen {:?}, {} picture(s), {} palette(s)", s.pcs.as_ref().map(|p| (p.w, p.h, p.state, p.objs.len())), s.ods.len(), s.pals.len())));
            sets.insert(i, s);
        }
        for i in 0..t.points.len() {
            if let crate::inner::pgs::Shown::Show(sc) = crate::inner::pgs::compose(&sets, i) {
                println!("point {i} shows {}x{} at {},{} on {}x{}", sc.pw, sc.ph, sc.x, sc.y, sc.w, sc.h);
            }
        }
        std::process::exit(0)
    }
    let (first, more) = crate::inner::lines(src, t, ix.scale, 30_000, std::sync::Arc::default());
    let mut all = first.recv().ok().flatten().unwrap_or_default();
    all.extend(more.iter().flatten());
    all.sort_by_key(|c| c.start);
    println!("{} lines read; first {:?}; last {:?}", all.len(), all.first().map(|c| (c.start, c.end, &c.lines)), all.last().map(|c| (c.start, &c.lines)));
    std::process::exit(0)
}

/// `--relay <address>`: passes an HLS stream through the app with `NEBULA_RELAY_HEADER` ("Name: value") and prints
/// the loopback address a player can read it from.
/// `--ahead <address>`: holds the stream in the download-ahead engine, prints its loopback address and the engine's
/// state every second (for timing the engine against the server itself).
pub fn ahead(url: &str) -> ! {
    let engine = ahead::Engine::start().expect("a loopback port");
    let headers = std::env::var("NEBULA_RELAY_HEADER").ok().and_then(|h| h.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))).into_iter().collect();
    let held = engine.open(url, headers, ahead::budget()).expect("an address that can be held");
    println!("{}", held.url);
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if let Some(st) = held.stats() {
            eprintln!("ahead: reading at {} MB, {} MB ahead, {} MB held, {:.1} Mb/s, {} lane(s)", st.pos >> 20, st.ahead >> 20, st.held >> 20, st.speed as f64 * 8.0 / 1e6, st.lanes);
        }
    }
}

pub fn relay(url: &str) -> ! {
    let engine = ahead::Engine::start().expect("a loopback port");
    let headers = std::env::var("NEBULA_RELAY_HEADER").ok().and_then(|h| h.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))).into_iter().collect();
    let r = engine.relay(url, headers);
    println!("{}", r.url);
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

/// `--dash <address>`: joins the stream and prints the loopback address a player can read it from.
/// `--fed <address>`: plays it the frame-fed way (with `NEBULA_FEED_FAKE=<speed>` through the stand-in
/// player, which with `NEBULA_FEED_DUMP=<folder>` writes down what it is fed). `NEBULA_FEED_JUMPS`
/// lists jumps as `seconds into the run:seconds of the film`, and `NEBULA_FEED_FROM` a place to start.
pub fn dash(url: &str, fed: bool) -> ! {
    let engine = ahead::Engine::start().expect("a loopback port");
    let (clean, keys) = dash::keys_of(url, &[]);
    let from = std::env::var("NEBULA_FEED_FROM").ok().and_then(|v| v.parse::<f64>().ok());
    // `NEBULA_CAP=<height>`: the picture the Quality list would choose.
    dash::set_cap(std::env::var("NEBULA_CAP").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
    let made = dash::start(&engine, &clean, keys, Vec::new(), "en", fed, from);
    let said = |made: &dash::Session| made.status.lock().map(|s| s.clone()).unwrap_or_default();
    let Some(handle) = &made.handle else {
        let mut player = media::Player::open_fed(&made, (1920, 1080)).unwrap_or_else(|e| {
            eprintln!("fed: {e}");
            std::process::exit(2)
        });
        let mut jumps: Vec<(f64, i64)> = std::env::var("NEBULA_FEED_JUMPS").unwrap_or_default().split(',').filter_map(|j| j.split_once(':')).filter_map(|(at, to)| Some((at.parse().ok()?, to.parse::<i64>().ok()? * 1000))).collect();
        let (began, mut told, mut last) = (Instant::now(), Instant::now(), 0i64);
        loop {
            for e in player.poll() {
                match e {
                    Event::Time(ms) => last = ms,
                    Event::Buffered(_) => {}
                    Event::Ended => {
                        eprintln!("fed: ended at {:.1} s", last as f64 / 1000.0);
                        drop(player);
                        std::process::exit(0)
                    }
                    Event::Failed(why) => {
                        eprintln!("fed: FAILED {why}");
                        std::process::exit(1)
                    }
                    other => eprintln!("fed: {other:?}"),
                }
            }
            if jumps.first().is_some_and(|(at, _)| began.elapsed().as_secs_f64() >= *at) {
                let (_, to) = jumps.remove(0);
                eprintln!("fed: jumping to {} s", to / 1000);
                player.seek(to);
            }
            if told.elapsed() > Duration::from_secs(1) {
                told = Instant::now();
                let waiting = made.frames.as_ref().map_or(0, |f| f.reach().1);
                eprintln!("fed: at {:.1} s · {} KB waiting · {}", last as f64 / 1000.0, waiting >> 10, said(&made).0);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    println!("{}", handle.url);
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let (text, failed) = said(&made);
        eprintln!("dash: {text}{} · {} KB waiting", if failed { " (FAILED)" } else { "" }, handle.feed.waiting() >> 10);
    }
}
