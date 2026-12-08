//! The add-on protocol: an add-on's manifest names its catalogs and says what
//! else it answers; a catalog is a list of titles; a title has details and,
//! from every add-on that offers them, streams.
use crate::images::fetch;
use serde_json::Value;
use std::sync::mpsc::Sender;
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct Item {
    pub id: String,
    /// "movie", "series", "tv", "channel"…
    pub kind: String,
    pub name: String,
    pub year: String,
    pub rating: String,
    pub poster: String,
    pub background: String,
    pub description: String,
    /// For something half watched: which episode and how much is left ("S1 E3 · 20m left").
    pub note: String,
    /// What it is in a few words, for Home's top line: "MOVIE · ACTION · ADVENTURE · 1H 40M · 2026".
    pub facts: String,
    /// The add-on whose catalog listed it (its place in the add-on list).
    pub addon: usize,
    /// The title's own logo (a picture of its name), when the catalog gives one.
    pub logo: String,
}

pub struct Addon {
    pub base: String,
    pub name: String,
    manifest: Value,
}

pub struct Row {
    /// Its place on Home: add-on first, then the catalog's place in the manifest.
    pub order: usize,
    pub title: String,
    /// The add-on it comes from, by name (Home says "from <name>" under the row's).
    pub from: String,
    pub items: Vec<Item>,
    /// For a row of half-watched titles: how far along each is (0 to 1). Empty otherwise.
    pub parts: Vec<f32>,
    /// The catalog the row shows the start of, when there is more to see.
    pub more: Option<More>,
}

/// A catalog of an add-on: where to ask for its further pages.
#[derive(Clone)]
pub struct More {
    pub base: String,
    pub kind: String,
    pub id: String,
    /// The add-on's place in the list (titles carry it).
    pub addon: usize,
}

pub enum Msg {
    /// The next add-on that answered (titles name it by its place in this order).
    Addon(Arc<Addon>),
    Row(Row),
    /// The account's record of where the viewer stopped in each title (the document's text).
    Progress(String),
    /// The account's My List (the document's text).
    Library(String),
    /// This profile's settings in the account (the document's text).
    Settings(String),
    /// How subtitles look, as the account has it (the document's text).
    SubStyle(String),
    /// The account's profiles: the two documents that list them.
    People(String, String),
    /// Every add-on's manifest has been read (the catalogs may still be on their way).
    AddonsIn,
    /// Every catalog has answered or failed.
    Done,
    Error(String),
}

#[derive(Clone, Default)]
pub struct Episode {
    pub id: String,
    pub season: u32,
    pub number: u32,
    pub title: String,
    pub overview: String,
    pub thumbnail: String,
    pub released: String,
}

#[derive(Clone, Default)]
pub struct Meta {
    pub item: Item,
    pub genres: Vec<String>,
    pub runtime: String,
    pub cast: Vec<String>,
    pub episodes: Vec<Episode>,
    /// The trailer's video id, when the catalog names one.
    pub trailer: Option<String>,
    /// The years it ran ("2022–2026") as the add-on writes them, its status ("Ended"), country, writers and directors.
    pub years: String,
    pub status: String,
    pub country: String,
    pub writers: Vec<String>,
    pub directors: Vec<String>,
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Stream {
    /// The add-on's own label for the row ("4K", "1080p HDR"…).
    pub name: String,
    /// The release line(s) under it.
    pub title: String,
    /// A web address the television can play; empty when there is none.
    pub url: String,
    /// Why this row cannot play on a television by itself, when it cannot.
    pub note: &'static str,
    /// The file's name, when the add-on gives it: how the same release is found for the next episode.
    pub file: String,
    /// The add-on's own mark for "the same release, next episode".
    pub binge: String,
    /// Subtitle files that come with this stream: (language, address).
    pub subs: Vec<(String, String)>,
    /// Headers the add-on says the stream's server must be sent.
    pub headers: Vec<(String, String)>,
    /// Keys the add-on supplies for a protected stream: (key id, key).
    pub keys: Vec<(String, String)>,
    /// A web page the row opens instead of playing (the protocol's `externalUrl`), shown as a code to scan.
    pub link: String,
}

pub enum StreamReply {
    From(String, Vec<Stream>),
    /// Every add-on that was asked has answered or given up.
    Done,
}

fn text(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// Text some catalogs send still written for a web page ("Tommy O&apos;Brien").
pub fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    s.replace("&apos;", "'").replace("&#39;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ").replace("&amp;", "&")
}

/// Words to show: a name, a description.
fn words(v: &Value, key: &str) -> String {
    unescape(&text(v, key))
}

fn strings(v: &Value, key: &str) -> Vec<String> {
    v.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(unescape)).collect()).unwrap_or_default()
}

pub fn kind_label(kind: &str) -> String {
    match kind {
        "movie" => "Movies".into(),
        "series" => "Series".into(),
        "tv" => "TV".into(),
        "channel" => "Channels".into(),
        other => {
            let mut c = other.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

impl Addon {
    pub fn new(base: &str, manifest: Value) -> Addon {
        Addon { base: base.to_string(), name: text(&manifest, "name"), manifest }
    }

    /// Whether this add-on answers `resource` ("meta", "stream", "subtitles") for a title.
    /// A resource is either named plainly, taking the manifest's own types and
    /// id prefixes, or carries its own. An add-on may name one resource twice.
    pub fn offers(&self, resource: &str, kind: &str, id: &str) -> bool {
        let fits = |scope: &Value| {
            let types = scope.get("types").or_else(|| self.manifest.get("types")).and_then(Value::as_array);
            let prefixes = scope.get("idPrefixes").or_else(|| self.manifest.get("idPrefixes")).and_then(Value::as_array);
            types.is_some_and(|t| t.iter().any(|x| x.as_str() == Some(kind))) && prefixes.map_or(true, |p| p.is_empty() || p.iter().any(|x| x.as_str().is_some_and(|x| id.starts_with(x))))
        };
        self.manifest.get("resources").and_then(Value::as_array).into_iter().flatten().any(|r| match r {
            Value::String(name) => name == resource && fits(&Value::Null),
            other => other.get("name").and_then(Value::as_str) == Some(resource) && fits(other),
        })
    }

    /// The catalogs that can be searched by name: (type, id).
    pub fn searchable(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for c in self.manifest.get("catalogs").and_then(Value::as_array).into_iter().flatten() {
            let named = c.get("extra").and_then(Value::as_array).is_some_and(|a| a.iter().any(|e| e.get("name").and_then(Value::as_str) == Some("search")));
            let listed = c.get("extraSupported").and_then(Value::as_array).is_some_and(|a| a.iter().any(|e| e.as_str() == Some("search")));
            if named || listed {
                out.push((text(c, "type"), text(c, "id")));
            }
        }
        out
    }

    /// The catalogs that can be listed without asking the viewer for anything: (type, id, name).
    pub fn browsable(&self) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        for c in self.manifest.get("catalogs").and_then(Value::as_array).into_iter().flatten() {
            let needs_extra = c.get("extraRequired").and_then(Value::as_array).is_some_and(|a| !a.is_empty())
                || c.get("extra").and_then(Value::as_array).is_some_and(|a| a.iter().any(|e| e.get("isRequired").and_then(Value::as_bool) == Some(true)));
            if !needs_extra {
                out.push((text(c, "type"), text(c, "id"), text(c, "name")));
            }
        }
        out
    }

    /// The same catalogs with the genres each can be narrowed to (its `genres`, else its `genre` extra's
    /// options, at most 60) and whether it hands out further pages (`skip`), for Discover.
    pub fn discoverable(&self) -> Vec<(String, String, String, Vec<String>, bool)> {
        let cats: Vec<&Value> = self.manifest.get("catalogs").and_then(Value::as_array).into_iter().flatten().collect();
        let browsable = self.browsable();
        cats.into_iter()
            .filter(|c| browsable.iter().any(|(k, i, _)| *k == text(c, "type") && *i == text(c, "id")) && !text(c, "id").is_empty())
            .map(|c| {
                let extra = c.get("extra").and_then(Value::as_array);
                let mut genres = strings(c, "genres");
                if genres.is_empty() {
                    genres = extra.into_iter().flatten().find(|e| e.get("name").and_then(Value::as_str) == Some("genre")).map(|e| strings(e, "options")).unwrap_or_default();
                }
                genres.truncate(60);
                let skip = extra.is_some_and(|a| a.iter().any(|e| e.get("name").and_then(Value::as_str) == Some("skip")))
                    || c.get("extraSupported").and_then(Value::as_array).is_some_and(|a| a.iter().any(|e| e.as_str() == Some("skip")));
                (text(c, "type"), text(c, "id"), text(c, "name"), genres, skip)
            })
            .collect()
    }
}

/// `text` as it may appear inside a web address.
pub fn url_part(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// "100 min" as "1h 40m"; anything else as it came.
fn runtime_words(runtime: &str) -> Option<String> {
    let r = runtime.trim();
    if r.is_empty() {
        return None;
    }
    match r.strip_suffix("min").map(str::trim).and_then(|n| n.parse::<u32>().ok()) {
        Some(mins) if mins >= 60 => Some(format!("{}h {}m", mins / 60, mins % 60)),
        Some(mins) => Some(format!("{mins}m")),
        None => Some(r.to_string()),
    }
}

/// An address's host alone ("addon.example.com"): what is shown or logged of an add-on. The rest of a configured
/// add-on's address carries its owner's settings and keys.
pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or("")
}

pub fn item_of(m: &Value, addon: usize) -> Option<Item> {
    let name = words(m, "name");
    if name.is_empty() {
        return None;
    }
    // A year only when it is one ("2026", "2019–2024"): a sports add-on's "🔴 LIVE" is no year.
    let info = text(m, "releaseInfo");
    let year: String = if info.len() >= 4 && info.as_bytes()[..4].iter().all(u8::is_ascii_digit) { info[..4].to_string() } else { String::new() };
    let kind = text(m, "type");
    let mut facts: Vec<String> = vec![kind.clone()];
    facts.extend(m["genres"].as_array().or(m["genre"].as_array()).into_iter().flatten().filter_map(Value::as_str).take(2).map(str::to_string));
    facts.extend(runtime_words(&text(m, "runtime")));
    facts.push(year.clone());
    let facts = facts.iter().filter(|f| !f.is_empty()).map(|f| f.to_uppercase()).collect::<Vec<_>>().join(" · ");
    Some(Item { id: text(m, "id"), kind, name, year, rating: text(m, "imdbRating"), poster: text(m, "poster"), background: text(m, "background"), description: words(m, "description"), note: String::new(), facts, addon, logo: text(m, "logo") })
}

pub fn parse_items(catalog: &Value, addon: usize) -> Vec<Item> {
    catalog.get("metas").and_then(Value::as_array).into_iter().flatten().filter_map(|m| item_of(m, addon)).collect()
}

pub fn parse_meta(v: &Value, addon: usize) -> Option<Meta> {
    let m = v.get("meta")?;
    let item = item_of(m, addon)?;
    let mut episodes: Vec<Episode> = Vec::new();
    for e in m.get("videos").and_then(Value::as_array).into_iter().flatten() {
        let num = |k: &str| e.get(k).and_then(Value::as_u64).unwrap_or(0) as u32;
        let first = |a: &str, b: &str| Some(text(e, a)).filter(|s| !s.is_empty()).unwrap_or_else(|| text(e, b));
        let id = text(e, "id");
        if id.is_empty() {
            continue;
        }
        episodes.push(Episode { id, season: num("season"), number: if e.get("episode").is_some() { num("episode") } else { num("number") }, title: first("title", "name"), overview: first("overview", "description"), thumbnail: text(e, "thumbnail"), released: text(e, "released").chars().take(10).collect() });
    }
    // Specials (season 0) come after the seasons, as on the web player.
    episodes.sort_by_key(|e| (e.season == 0, e.season, e.number));
    let years = text(m, "releaseInfo");
    let years = if years.len() >= 4 && years.as_bytes()[..4].iter().all(u8::is_ascii_digit) { years } else { String::new() };
    Some(Meta {
        item,
        genres: strings(m, "genres"),
        runtime: text(m, "runtime"),
        cast: strings(m, "cast"),
        episodes,
        trailer: crate::detail::trailer::of(m),
        years,
        status: text(m, "status"),
        country: text(m, "country"),
        writers: strings(m, "writer"),
        directors: strings(m, "director"),
    })
}

pub fn parse_streams(v: &Value) -> Vec<Stream> {
    let mut out = Vec::new();
    for s in v.get("streams").and_then(Value::as_array).into_iter().flatten() {
        let url = text(s, "url");
        let title = Some(text(s, "title")).filter(|t| !t.is_empty()).unwrap_or_else(|| text(s, "description"));
        let playable = url.starts_with("http://") || url.starts_with("https://");
        let note = if playable {
            ""
        } else if s.get("infoHash").is_some() {
            "A torrent: it needs a link service to play here"
        } else if s.get("externalUrl").is_some() {
            "Opens on a phone or a computer"
        } else if s.get("ytId").is_some() {
            "A video on another site"
        } else {
            "No address to play"
        };
        let subs = s["subtitles"].as_array().into_iter().flatten().filter_map(|t| Some((text(t, "lang"), t["url"].as_str().filter(|u| u.starts_with("http"))?.to_string()))).collect();
        let wanted = &s["behaviorHints"]["proxyHeaders"]["request"];
        let headers = wanted.as_object().or(s["behaviorHints"]["headers"].as_object()).into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect();
        let keys = s["clearKeys"].as_object().or(s["keys"].as_object()).or(s["behaviorHints"]["clearKeys"].as_object()).into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect();
        out.push(Stream { name: text(s, "name"), title, url: if playable { url } else { String::new() }, note, file: text(&s["behaviorHints"], "filename"), binge: text(&s["behaviorHints"], "bingeGroup"), subs, headers, keys , link: Some(text(s, "externalUrl")).filter(|u| !playable && (u.starts_with("http://") || u.starts_with("https://"))).unwrap_or_default() });
    }
    out
}

pub fn get_json(agent: &ureq::Agent, url: &str) -> Option<Value> {
    serde_json::from_slice(&fetch(agent, url)?).ok()
}

/// Loads every add-on and its rows on background threads and reports them as they answer.
pub fn load(agent: ureq::Agent, addons: Vec<String>, max_rows: usize, max_cards: usize, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let mut workers = Vec::new();
        // Place 0 on Home is kept for Continue Watching.
        let mut order = 1;
        // An add-on's number is its place among those that answered: titles carry it.
        let mut answered = 0;
        for addon in addons {
            let base = addon.trim_end_matches("/manifest.json").trim_end_matches('/').to_string();
            let Some(manifest) = get_json(&agent, &format!("{base}/manifest.json")) else {
                let _ = tx.send(Msg::Error(format!("No answer from {}", host_of(&base))));
                continue;
            };
            let addon = Arc::new(Addon::new(&base, manifest));
            let _ = tx.send(Msg::Addon(addon.clone()));
            let ix = answered;
            answered += 1;
            for (kind, id, name) in addon.browsable() {
                if order > max_rows {
                    break;
                }
                let (agent, tx, base, place, from) = (agent.clone(), tx.clone(), base.clone(), order, addon.name.clone());
                order += 1;
                workers.push(std::thread::spawn(move || {
                    let Some(cat) = get_json(&agent, &format!("{base}/catalog/{kind}/{id}.json")) else {
                        eprintln!("nebula-native: no answer for {kind}/{id} from {}", host_of(&base));
                        return;
                    };
                    let mut items = parse_items(&cat, ix);
                    if max_cards > 0 {
                        items.truncate(max_cards);
                    }
                    if !items.is_empty() {
                        let more = Some(More { base: base.clone(), kind: kind.clone(), id: id.clone(), addon: ix });
                        let _ = tx.send(Msg::Row(Row { order: place, title: format!("{name} · {}", kind_label(&kind)), from: from.clone(), items, parts: Vec::new(), more }));
                    }
                }));
            }
        }
        let _ = tx.send(Msg::AddonsIn);
        for w in workers {
            let _ = w.join();
        }
        let _ = tx.send(Msg::Done);
    });
}

/// Asks every searchable catalog of every add-on for `query`, all at once, and
/// answers once with what they found: each title once, in the add-ons' order.
pub fn search(agent: ureq::Agent, addons: &[Arc<Addon>], query: &str, tx: Sender<Vec<Item>>) {
    let asks: Vec<(usize, String)> = addons.iter().enumerate().flat_map(|(ix, a)| a.searchable().into_iter().map(move |(kind, id)| (ix, format!("{}/catalog/{kind}/{id}/search={}.json", a.base, url_part(query))))).collect();
    std::thread::spawn(move || {
        let workers: Vec<_> = asks
            .into_iter()
            .map(|(ix, url)| {
                let agent = agent.clone();
                std::thread::spawn(move || get_json(&agent, &url).map(|v| parse_items(&v, ix)).unwrap_or_default())
            })
            .collect();
        let mut found: Vec<Item> = Vec::new();
        for w in workers {
            for item in w.join().unwrap_or_default() {
                if !found.iter().any(|f| f.id == item.id && f.kind == item.kind) {
                    found.push(item);
                }
            }
        }
        found.truncate(60);
        let _ = tx.send(found);
    });
}

/// A title's details: from the add-on that listed it when it answers details, else the first that does.
pub fn fetch_meta(agent: ureq::Agent, addons: Vec<Arc<Addon>>, item: Item, tx: Sender<Option<Meta>>) {
    std::thread::spawn(move || {
        let mut order: Vec<usize> = (0..addons.len()).collect();
        order.sort_by_key(|&i| i != item.addon);
        for i in order {
            let a = &addons[i];
            if !a.offers("meta", &item.kind, &item.id) {
                continue;
            }
            if let Some(meta) = get_json(&agent, &format!("{}/meta/{}/{}.json", a.base, item.kind, item.id)).and_then(|v| parse_meta(&v, i)) {
                let _ = tx.send(Some(meta));
                return;
            }
        }
        let _ = tx.send(None);
    });
}

/// The show an episode id belongs to ("tt0944947:1:2" -> "tt0944947", "tmdb:1399:1:2" -> "tmdb:1399"), as the web player reads it.
pub fn series_root(id: &str) -> String {
    let segs: Vec<&str> = id.split(':').collect();
    if segs.len() < 2 {
        return id.to_string();
    }
    let first = segs[0].strip_prefix("tt").unwrap_or(segs[0]);
    if !first.is_empty() && first.chars().all(|c| c.is_ascii_digit()) {
        segs[0].to_string()
    } else {
        segs[..2].join(":")
    }
}

fn imdb_of(v: &Value) -> Option<String> {
    let s = v.as_str()?;
    let head = s.split(':').next()?;
    let digits = head.strip_prefix("tt")?;
    (5..=10).contains(&digits.len()).then_some(())?;
    digits.chars().all(|c| c.is_ascii_digit()).then(|| head.to_string())
}

/// A title's IMDb id from its details: imdb_id, imdbId, a tt id, an IMDb link.
pub fn meta_imdb(meta: &Value) -> Option<String> {
    for k in ["imdb_id", "imdbId", "imdb", "id"] {
        if let Some(t) = meta.get(k).and_then(imdb_of) {
            return Some(t);
        }
    }
    meta.get("links").and_then(Value::as_array).into_iter().flatten().find_map(|l| {
        let u = l.get("url").and_then(Value::as_str)?;
        let at = u.find("imdb.com/title/tt")? + "imdb.com/title/".len();
        imdb_of(&Value::String(u[at..].split(|c: char| c == '/' || c == '?').next()?.to_string()))
    })
}

/// The IMDb form of a title or episode id, from the title's details ("" when they give none). A catalog may name its
/// titles its own way (tmdb:…, an add-on's own scheme); stream add-ons that know only IMDb ids are asked with this.
/// An episode takes its own IMDb numbering when its details give it (Kitsu: imdb_id, imdbSeason, imdbEpisode), else
/// the season and episode only of an id that says both after the show; a single absolute number is never guessed.
pub fn imdb_alias_of(meta: &Value, id: &str, root: &str) -> String {
    let tt = meta_imdb(meta);
    if root == id {
        return tt.unwrap_or_default();
    }
    let video = meta.get("videos").and_then(Value::as_array).into_iter().flatten().find(|v| v.get("id").and_then(Value::as_str) == Some(id));
    let num = |v: &Value, k: &str| v.get(k).and_then(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.parse().ok())));
    if let Some(v) = video {
        let vtt = v.get("imdb_id").and_then(imdb_of).or_else(|| tt.clone());
        if let (Some(t), Some(s), Some(e)) = (vtt, num(v, "imdbSeason"), num(v, "imdbEpisode")) {
            if e > 0 {
                return format!("{t}:{s}:{e}");
            }
        }
    }
    let Some(tt) = tt else { return String::new() };
    if id.split(':').count() != root.split(':').count() + 2 {
        return String::new();
    }
    let mut tail = id.rsplit(':').map(|x| x.parse::<u64>().ok());
    let (e, s) = (tail.next().flatten(), tail.next().flatten());
    let (s, e) = match video.map(|v| (num(v, "season"), num(v, "episode"))) {
        Some((Some(vs), Some(ve))) => (Some(vs), Some(ve)),
        _ => (s, e),
    };
    match (s, e) {
        (Some(s), Some(e)) if e > 0 => format!("{tt}:{s}:{e}"),
        _ => String::new(),
    }
}

/// Asks the add-ons that give details for this title, in order, and reads its IMDb form from the first answer.
fn imdb_alias(agent: &ureq::Agent, addons: &[Arc<Addon>], kind: &str, id: &str) -> String {
    let root = if kind == "movie" { id.to_string() } else { series_root(id) };
    for a in addons.iter().filter(|a| a.offers("meta", kind, &root)) {
        if let Some(meta) = get_json(agent, &format!("{}/meta/{kind}/{root}.json", a.base)).and_then(|v| v.get("meta").cloned()).filter(Value::is_object) {
            return imdb_alias_of(&meta, id, &root);
        }
    }
    String::new()
}

/// The add-ons `fetch_streams` asks for this title, by name, in their order.
pub fn stream_askers(addons: &[Arc<Addon>], kind: &str, id: &str) -> Vec<String> {
    let direct = addons.iter().filter(|a| a.offers("stream", kind, id));
    let by_imdb = addons.iter().filter(|a| !id.starts_with("tt") && !a.offers("stream", kind, id) && a.offers("stream", kind, "tt0000000"));
    direct.chain(by_imdb).map(|a| a.name.clone()).collect()
}

/// Asks every add-on that offers streams for this title, all at once. Returns how many were asked.
/// A title whose id is not an IMDb one is also asked of the add-ons that know only IMDb ids, under its IMDb form.
pub fn fetch_streams(agent: ureq::Agent, addons: &[Arc<Addon>], kind: &str, id: &str, tx: Sender<StreamReply>) -> usize {
    let asked: Vec<Arc<Addon>> = addons.iter().filter(|a| a.offers("stream", kind, id)).cloned().collect();
    let by_imdb: Vec<Arc<Addon>> = if id.starts_with("tt") { Vec::new() } else { addons.iter().filter(|a| !a.offers("stream", kind, id) && a.offers("stream", kind, "tt0000000")).cloned().collect() };
    let n = asked.len() + by_imdb.len();
    let (kind, id) = (kind.to_string(), id.to_string());
    let all: Vec<Arc<Addon>> = addons.to_vec();
    std::thread::spawn(move || {
        let ask = |a: Arc<Addon>, sid: String| {
            let (agent, tx, kind) = (agent.clone(), tx.clone(), kind.clone());
            std::thread::spawn(move || {
                let streams = if sid.is_empty() { Vec::new() } else { get_json(&agent, &format!("{}/stream/{kind}/{sid}.json", a.base)).map(|v| parse_streams(&v)).unwrap_or_default() };
                let _ = tx.send(StreamReply::From(a.name.clone(), streams));
            })
        };
        let mut workers: Vec<_> = asked.into_iter().map(|a| ask(a, id.clone())).collect();
        if !by_imdb.is_empty() {
            let alias = imdb_alias(&agent, &all, &kind, &id);
            workers.extend(by_imdb.into_iter().map(|a| ask(a, alias.clone())));
        }
        for w in workers {
            let _ = w.join();
        }
        let _ = tx.send(StreamReply::Done);
    });
    n
}

#[cfg(test)]
mod tests;
