//! The streams page's tests.
use super::*;

#[test]
fn symbols_the_font_cannot_draw_leave_no_holes() {
    assert_eq!(plain("👤 154 💾 53.75 GB ⚙️ TorrentGalaxy"), "154 53.75 GB TorrentGalaxy");
    assert_eq!(plain("[TB⚡] Comet 4K"), "[TB ] Comet 4K");
    assert_eq!(plain("Ein Film · größer"), "Ein Film · größer");
    // Other scripts keep every mark they are written with.
    assert_eq!(plain("ക്ഷേത്രം 🎬 1080p"), "ക്ഷേത്രം 1080p");
}

#[test]
fn a_card_says_what_the_release_is_the_og_way() {
    let st = Stream { name: "Torrentio\n4k DV | HDR".into(), title: "The.Film.2008.UHD.BluRay.2160p.TrueHD.5.1.DV.HEVC.REMUX-GRP.mkv\n👤 154 💾 53.75 GB ⚙️ TorrentGalaxy".into(), url: "https://x".into(), ..Stream::default() };
    let row = look::row_of(st, "Torrentio");
    assert_eq!((row.res, row.title.as_str(), row.tags.as_str(), row.size.as_str(), row.seeds.as_str()), ("4K", "The Film 2008", "\u{b7} BDRemux \u{b7} HEVC", "53.75 GB", "154"));
    assert_eq!(row.badges, ["dolby_vision", "truehd"]);
    assert_eq!(row.pills, ["Torrentio", "TorrentGalaxy"]);
    // A debrid add-on's own marker is a pill of its own.
    let cached = look::row_of(Stream { name: "[RD+] Torrentio\n4k".into(), title: "Film.2024.2160p.WEB-DL.DDP5.1.mkv\n💾 20 GB".into(), url: "https://x".into(), ..Stream::default() }, "Torrentio");
    assert_eq!(cached.pills, ["Torrentio", "[RD+]"]);
    assert_eq!(look::own_words("Comet | 4K", "Comet"), "4K");
    // A row that opens a page is a link row.
    let page = look::row_of(Stream { name: "Fixture\nSite".into(), title: "Watch on the site".into(), link: "https://example.org".into(), ..Stream::default() }, "F");
    assert_eq!(page.page, Some(("Fixture Site".to_string(), "Watch on the site".to_string())));
}
