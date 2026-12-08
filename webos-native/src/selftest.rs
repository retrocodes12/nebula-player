//! Exercises everything that needs no screen, so a build for another chip can
//! be checked where no television is at hand: the network over TLS, the add-on
//! answers, picture decoding and the font rasteriser. Prints one line per step.
use crate::{addon, images};
use serde_json::Value;
use std::time::{Duration, Instant};

pub fn run(addon_url: &str) -> i32 {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).user_agent("Nebula").build().into();
    let base = addon_url.trim_end_matches("/manifest.json").trim_end_matches('/').to_string();
    let font = fontdue::Font::from_bytes(include_bytes!("../assets/Geist-SemiBold.ttf") as &[u8], fontdue::FontSettings::default()).expect("bundled font");
    let (m, bitmap) = font.rasterize('N', 60.0);
    let ink: u32 = bitmap.iter().map(|&v| v as u32).sum();
    println!("font: 'N' at 60 px is {}x{}, ink {}", m.width, m.height, ink);
    if ink == 0 {
        return 3;
    }
    let json = |url: &str| images::fetch(&agent, url).and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let Some(manifest) = json(&format!("{base}/manifest.json")) else {
        println!("network: no manifest from {base}");
        return 3;
    };
    let a = addon::Addon::new(&base, manifest);
    let catalogs = a.browsable();
    println!("manifest: {} with {} catalogs to list", a.name, catalogs.len());
    let Some((kind, id, _)) = catalogs.first() else { return 3 };
    let Some(items) = json(&format!("{base}/catalog/{kind}/{id}.json")).map(|v| addon::parse_items(&v, 0)) else {
        println!("network: no catalog {kind}/{id}");
        return 3;
    };
    println!("catalog: {} titles, first \"{}\"", items.len(), items.first().map_or("", |i| i.name.as_str()));
    let Some(first) = items.first() else { return 3 };
    if a.offers("meta", &first.kind, &first.id) {
        match json(&format!("{base}/meta/{}/{}.json", first.kind, first.id)).and_then(|v| addon::parse_meta(&v, 0)) {
            Some(meta) => println!("details: \"{}\", {} genres, {} episodes", meta.item.name, meta.genres.len(), meta.episodes.len()),
            None => {
                println!("network: no details for {}", first.id);
                return 3;
            }
        }
    }
    let Some(poster) = items.iter().find(|i| !i.poster.is_empty()).map(|i| i.poster.clone()) else { return 3 };
    let started = Instant::now();
    let Some(pic) = images::fetch(&agent, &poster).and_then(|b| images::decode(&b, 250, 375)) else {
        println!("picture: could not load {poster}");
        return 3;
    };
    let mean = pic.rgb.iter().map(|&v| v as u64).sum::<u64>() / pic.rgb.len().max(1) as u64;
    println!("picture: {}x{} in {} ms, mean level {}", pic.w, pic.h, started.elapsed().as_millis(), mean);
    println!("selftest ok");
    0
}
