use super::*;
use serde_json::json;

fn addon(manifest: Value) -> Addon {
    Addon::new("https://x.test", manifest)
}

#[test]
fn browsable_skips_catalogs_that_need_an_answer() {
    let a = addon(json!({"catalogs": [
        {"type": "movie", "id": "top", "name": "Popular", "extra": [{"name": "genre"}, {"name": "skip"}]},
        {"type": "movie", "id": "year", "name": "New", "extra": [{"name": "genre", "isRequired": true}]},
        {"type": "series", "id": "cal", "name": "Calendar", "extraRequired": ["ids"]}
    ]}));
    assert_eq!(a.browsable(), vec![("movie".to_string(), "top".to_string(), "Popular".to_string())]);
}

#[test]
fn items_keep_the_year_and_drop_the_nameless() {
    let c = json!({"metas": [
        {"id": "tt1", "type": "series", "name": "The Bear", "releaseInfo": "2022-2026", "imdbRating": "8.5", "poster": "p"},
        {"poster": "x"}
    ]});
    let items = parse_items(&c, 3);
    assert_eq!(items.len(), 1);
    assert_eq!((items[0].year.as_str(), items[0].rating.as_str(), items[0].id.as_str(), items[0].addon), ("2022", "8.5", "tt1", 3));
}

#[test]
fn searchable_catalogs_and_addresses() {
    let a = addon(json!({"catalogs": [
        {"type": "movie", "id": "top", "extra": [{"name": "search"}, {"name": "genre"}]},
        {"type": "series", "id": "top", "extraSupported": ["search"]},
        {"type": "movie", "id": "year", "extra": [{"name": "genre"}]}
    ]}));
    assert_eq!(a.searchable(), vec![("movie".to_string(), "top".to_string()), ("series".to_string(), "top".to_string())]);
    assert_eq!(url_part("the bear 2: é"), "the%20bear%202%3A%20%C3%A9");
}

#[test]
fn kind_labels() {
    assert_eq!(kind_label("movie"), "Movies");
    assert_eq!(kind_label("anime"), "Anime");
}

#[test]
fn a_plain_resource_takes_the_manifests_types_and_prefixes() {
    let a = addon(json!({"resources": ["catalog", "stream"], "types": ["movie", "series"], "idPrefixes": ["tt"]}));
    assert!(a.offers("stream", "movie", "tt123"));
    assert!(!a.offers("stream", "movie", "kitsu:1"));
    assert!(!a.offers("stream", "tv", "tt123"));
    assert!(!a.offers("meta", "movie", "tt123"));
}

#[test]
fn a_resource_with_its_own_scope_and_one_named_twice() {
    let a = addon(json!({"types": ["movie"], "resources": [
        {"name": "stream", "types": ["tv"], "idPrefixes": ["ch:"]},
        {"name": "stream", "types": ["series"]},
        {"name": "meta", "types": ["tv"], "idPrefixes": []}
    ]}));
    assert!(a.offers("stream", "tv", "ch:9"));
    assert!(!a.offers("stream", "tv", "tt1"));
    assert!(a.offers("stream", "series", "anything"));
    assert!(a.offers("meta", "tv", "whatever"));
}

#[test]
fn details_sort_episodes_and_put_specials_last() {
    let v = json!({"meta": {"id": "tt1", "type": "series", "name": "Show", "genres": ["Drama"], "runtime": "30 min", "videos": [
        {"id": "tt1:2:1", "season": 2, "episode": 1, "title": "Two"},
        {"id": "tt1:0:1", "season": 0, "episode": 1, "name": "Special"},
        {"id": "tt1:1:2", "season": 1, "number": 2, "name": "B", "description": "about b", "released": "2024-05-06T00:00:00.000Z"},
        {"id": "tt1:1:1", "season": 1, "episode": 1, "title": "A"}
    ]}});
    let m = parse_meta(&v, 0).unwrap();
    let order: Vec<&str> = m.episodes.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(order, ["tt1:1:1", "tt1:1:2", "tt1:2:1", "tt1:0:1"]);
    assert_eq!((m.episodes[1].title.as_str(), m.episodes[1].overview.as_str(), m.episodes[1].released.as_str()), ("B", "about b", "2024-05-06"));
    assert_eq!(m.genres, ["Drama"]);
}

#[test]
fn streams_say_why_a_row_cannot_play() {
    let v = json!({"streams": [
        {"name": "4K", "title": "Film.2160p.mkv", "url": "https://h.test/f.mkv"},
        {"name": "T", "description": "torrent row", "infoHash": "abc"},
        {"name": "Ext", "externalUrl": "https://site.test"},
        {"name": "Odd", "url": "magnet:?xt=1"}
    ]});
    let s = parse_streams(&v);
    assert_eq!(s.len(), 4);
    assert!(s[0].note.is_empty() && s[0].url.ends_with("f.mkv"));
    assert!(s[1].url.is_empty() && s[1].note.contains("torrent") && s[1].title == "torrent row");
    assert!(s[2].note.contains("phone"));
    assert!(s[3].url.is_empty() && !s[3].note.is_empty());
}

#[test]
fn catalog_text_written_for_a_web_page_is_read_plainly() {
    assert_eq!(unescape("Tommy O&apos;Brien"), "Tommy O'Brien");
    assert_eq!(unescape("Fast &amp; Furious &#39;Tokyo&#39;"), "Fast & Furious 'Tokyo'");
    assert_eq!(unescape("plain"), "plain");
}

#[test]
fn only_the_host_of_an_addon_is_shown() {
    assert_eq!(host_of("https://addon.example.com/c/eyJzZWNyZXQiOjF9/manifest.json"), "addon.example.com");
    assert_eq!(host_of("http://127.0.0.1:8871"), "127.0.0.1:8871");
    assert_eq!(host_of("addon.example.com/x?k=1"), "addon.example.com");
}

#[test]
fn a_catalog_title_finds_its_imdb_form() {
    assert_eq!(series_root("tt0944947:1:2"), "tt0944947");
    assert_eq!(series_root("tmdb:1399:1:2"), "tmdb:1399");
    assert_eq!(series_root("kitsu:42:3"), "kitsu:42");
    let film = json!({"id": "tmdb:555", "imdb_id": "tt0111161"});
    assert_eq!(imdb_alias_of(&film, "tmdb:555", "tmdb:555"), "tt0111161");
    let linked = json!({"id": "x:9", "links": [{"name": "7.1", "category": "imdb", "url": "https://imdb.com/title/tt0068646/"}]});
    assert_eq!(imdb_alias_of(&linked, "x:9", "x:9"), "tt0068646");
    assert_eq!(imdb_alias_of(&json!({"id": "x:9"}), "x:9", "x:9"), "");
    // an episode: its season and number after the show
    let show = json!({"id": "tmdb:1399", "imdb_id": "tt0944947", "videos": [{"id": "tmdb:1399:1:2", "season": 1, "episode": 2}]});
    assert_eq!(imdb_alias_of(&show, "tmdb:1399:1:2", "tmdb:1399"), "tt0944947:1:2");
    // an anime: IMDb's own numbering when given, never a guessed season for an absolute number
    let anime = json!({"id": "kitsu:42", "imdb_id": "tt2560140", "videos": [
        {"id": "kitsu:42:30", "episode": 30, "imdb_id": "tt2560140", "imdbSeason": 2, "imdbEpisode": 5},
        {"id": "kitsu:42:31", "episode": 31}]});
    assert_eq!(imdb_alias_of(&anime, "kitsu:42:30", "kitsu:42"), "tt2560140:2:5");
    assert_eq!(imdb_alias_of(&anime, "kitsu:42:31", "kitsu:42"), "");
}
