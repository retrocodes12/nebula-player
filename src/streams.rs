//! The streams for one title: the title on the left over its backdrop, and on
//! the right a glass panel with the add-ons as filter chips over the stream
//! cards. Every add-on that offers streams is asked at once and its rows appear
//! as it answers. OK plays a row.
mod launch;
pub use launch::note_brief;
mod link;
mod look;

use crate::addon::{self, Stream, StreamReply};
use crate::pics::Pics;
use crate::play::{one_line, Play, Series};
use crate::player::PlayerScreen;
use crate::progress::Watch;
use crate::release;
use crate::render::Renderer;
use crate::text::Text;
use crate::ui::{Button, Nav, Screen, Services};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

const BACKDROP: u64 = 1;
/// The og's list (`#streamList`): its left edge and width, under the 400 px hero.
const LIST_X: f32 = 136.0;
const LIST_W: f32 = 1600.0;
const HERO_H: f32 = 400.0;
/// Cards are this far apart (`.sgrp { gap: 10px }`); a head over a group of them takes this much.
const GAP: f32 = 10.0;
const HEAD: f32 = 46.0;

struct Row {
    stream: Stream,
    addon: String,
    /// "4K", "1080p"…, for the player's line and the card's plate.
    res: &'static str,
    /// Its only sound is DTS, which this TV plays in silence.
    silent: bool,
    /// The card's title: the release's, read from its file name, else the add-on's own name for the row.
    title: String,
    /// "· BDRemux · HEVC" after the title.
    tags: String,
    /// The og's badge pictures (`crate::badges`).
    badges: Vec<&'static str>,
    size: String,
    seeds: String,
    /// The add-on, the add-on's own words, the service inside it: a pill each.
    pills: Vec<String>,
    /// The file's name at the card's foot.
    file: String,
    /// A row that opens a page rather than plays (the og's link row): its name and words.
    page: Option<(String, String)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    /// The round back button.
    Back,
    /// A chip: 0 = ask again, 1 = All, 2.. = an add-on (shown only when two add-ons or more sent streams).
    Chip(usize),
    /// A card, by its place among the shown ones.
    Card(usize),
}

pub struct Streams {
    line: String,
    episode: String,
    /// The show around an episode, so the player can go on to the next one.
    series: Option<Arc<Series>>,
    /// The release chosen for this title last time, and whether the viewer has pressed anything yet.
    last: Option<crate::play::Sig>,
    touched: bool,
    watch: Watch,
    rx: Receiver<StreamReply>,
    /// Add-ons still to answer.
    waiting: usize,
    done: bool,
    rows: Vec<Row>,
    /// The add-ons that sent streams, in the order they answered: the chips.
    addons: Vec<String>,
    /// Show only this add-on's rows.
    only: Option<String>,
    focus: Focus,
    scroll: f32,
    /// How fast `scroll` is moving (its spring).
    glide: f32,
    target: f32,
    /// A row's reason for not playing, shown until this time.
    notice: (String, f32),
    pics: Pics,
    /// When the page opened, and whether the player's own pick was made (it is made once: not on the way back).
    opened: Option<f32>,
    picked: bool,
    /// The add-ons asked, each with how many streams it gave once it answered (the launch card's chips).
    asked: Vec<(String, Option<usize>)>,
    /// The row the pick chose and when (the card says it for a moment).
    chosen: Option<(usize, f32)>,
    /// Opened by Shelf: the best stream is picked even when Settings says not to, and Back goes back to Shelf.
    shelf: bool,
    played: bool,
    /// Streams that turned out to be stand-in clips: never chosen again here. The pick is a retry (the card says so).
    failed: Vec<String>,
    retry: bool,
    /// The rows in the order the settings ask for, as places in `rows`.
    order: Vec<usize>,
    /// A row that opens a web page, shown as a code to scan.
    link: Option<link::Link>,
    /// The show of an episode opened from Continue Watching, while it is looked up.
    show_rx: Option<Receiver<Option<addon::Meta>>>,
}

/// A line of an add-on's text without the little pictures add-ons decorate it
/// with (no font here draws them): they are dropped instead of leaving holes.
pub fn plain(s: &str) -> String {
    let picture = |c: char| matches!(c as u32, 0x2190..=0x2BFF | 0x1F000..=0x1FAFF | 0xFE00..=0xFE0F | 0x20D0..=0x20FF | 0xE0000..=0xE007F);
    one_line(&s.chars().map(|c| if picture(c) { ' ' } else { c }).collect::<String>())
}

impl Streams {
    /// `line` goes under the title (genres and year, or the episode); `episode` names the episode for the player.
    pub fn new(watch: Watch, line: &str, episode: &str, series: Option<Arc<Series>>, sv: &Services) -> Streams {
        let (tx, rx) = channel();
        let waiting = addon::fetch_streams(sv.agent.clone(), &sv.addons, &watch.kind, &watch.id, tx);
        let asked = sv.addons.iter().filter(|a| a.offers("stream", &watch.kind, &watch.id)).map(|a| (a.name.clone(), None)).collect();
        let mut pics = Pics::new(&sv.loader);
        pics.want(BACKDROP, &watch.back, (1280.0 * sv.s) as u32, (720.0 * sv.s) as u32);
        Streams { line: line.to_string(), episode: episode.to_string(), series, last: crate::play::recall(&watch.kind, &watch.id), touched: false, watch, rx, waiting, done: waiting == 0, rows: Vec::new(), addons: Vec::new(), only: None, focus: Focus::Card(0), scroll: 0.0, glide: 0.0, target: 0.0, notice: (String::new(), 0.0), pics, opened: None, picked: false, asked, chosen: None, shelf: false, played: false, failed: Vec::new(), retry: false, order: Vec::new(), link: None, show_rx: None }
    }

    /// The rows the chosen chip lets through, with their place in the whole list. A row that can neither play
    /// nor open a page (a torrent with no link service) is not shown, as the og's TV list does not.
    fn shown(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self.order.iter().copied().filter(|i| self.only.as_ref().map_or(true, |a| &self.rows[*i].addon == a) && (!self.rows[*i].stream.url.is_empty() || self.rows[*i].page.is_some())).collect();
        // The release played last time heads the list (the og's "Last played", issue #20).
        if let Some(at) = v.iter().position(|i| self.is_last(*i)) {
            let i = v.remove(at);
            v.insert(0, i);
        }
        v
    }

    /// Row `i` is the release chosen for this title last time.
    fn is_last(&self, i: usize) -> bool {
        let row = &self.rows[i];
        !row.stream.url.is_empty() && self.last.as_ref().is_some_and(|sig| row.addon == sig.addon && crate::play::matches(&row.stream, sig))
    }

    /// The list's heads (`.streamsec .rowhead`): "Last played" over the first card when it is last time's, then
    /// "Others" over the rest. Their room above card `at`.
    fn heads_over(&self, shown: &[usize], at: usize) -> f32 {
        let last = shown.first().is_some_and(|i| self.is_last(*i));
        match at {
            _ if !last => 0.0,
            0 => HEAD,
            _ if shown.len() > 1 => 2.0 * HEAD,
            _ => HEAD,
        }
    }

    /// The add-on chips show only when two add-ons or more sent streams (the og's `updateStreamFilters`).
    fn chips_shown(&self) -> bool {
        self.addons.len() >= 2
    }

    /// Where the list starts on the page: under the hero, and under the chips when they show.
    fn list_y(&self) -> f32 {
        if self.chips_shown() { HERO_H + 79.0 } else { HERO_H + 6.0 }
    }

    /// Where a shown card starts on the page, and how tall it is.
    fn card_at(&self, shown: &[usize], at: usize) -> (f32, f32) {
        let mut y = self.list_y() + self.heads_over(shown, at);
        for i in shown.iter().take(at) {
            y += look::height(&self.rows[*i]) + GAP;
        }
        (y, shown.get(at).map_or(0.0, |i| look::height(&self.rows[*i])))
    }

    /// The page scrolls so the lit card shows whole (the og's scrolling into view, 20 px from the edges).
    fn follow(&mut self) {
        let shown = self.shown();
        self.target = match self.focus {
            Focus::Card(at) if at > 0 => {
                let (top, h) = self.card_at(&shown, at);
                self.target.max(top + h - 1060.0).min(top - 20.0).max(0.0)
            }
            _ => 0.0,
        };
    }

    fn ask_again(&mut self, sv: &Services) {
        let (tx, rx) = channel();
        self.waiting = addon::fetch_streams(sv.agent.clone(), &sv.addons, &self.watch.kind, &self.watch.id, tx);
        self.asked = sv.addons.iter().filter(|a| a.offers("stream", &self.watch.kind, &self.watch.id)).map(|a| (a.name.clone(), None)).collect();
        (self.rx, self.done, self.only, self.focus, self.target) = (rx, self.waiting == 0, None, Focus::Card(0), 0.0);
        self.rows.clear();
        self.addons.clear();
        self.order.clear();
        // A pick made among the rows just let go is no longer one.
        if self.chosen.take().is_some() {
            crate::player::cool();
        }
        self.retry = false;
    }

    /// Puts the rows in the order the settings ask for.
    fn reorder(&mut self, sv: &Services) {
        let keys: Vec<crate::pick::Key> = self.rows.iter().map(|r| crate::pick::Key { group: self.addons.iter().position(|a| *a == r.addon).unwrap_or(0), silent: r.silent, playable: !r.stream.url.is_empty(), res: r.res, size: release::parse(&r.stream.name, &r.stream.title).size }).collect();
        self.order = crate::pick::order(&keys, crate::pick::floor(&sv.prefs), crate::pick::sort(&sv.prefs));
    }

    /// The row the player picks by itself: the release chosen last time ("same"), else the first that plays.
    fn auto_row(&self, mode: &str) -> Option<usize> {
        let playable = |i: &usize| !self.rows[*i].stream.url.is_empty() && !self.failed.contains(&self.rows[*i].stream.url);
        // Never a row this TV plays in silence while another is there.
        let sounding = |i: &usize| playable(i) && !self.rows[*i].silent;
        let same = self.last.as_ref().filter(|_| mode == "same").and_then(|sig| self.order.iter().copied().filter(playable).find(|i| self.rows[*i].addon == sig.addon && crate::play::matches(&self.rows[*i].stream, sig)));
        same.or_else(|| self.order.iter().copied().find(sounding)).or_else(|| self.order.iter().copied().find(playable))
    }

    /// How the pick is made by itself: Settings › Streams, or "same as last time" for a title Shelf sent.
    pub(super) fn auto_mode(&self, sv: &Services) -> &'static str {
        match crate::pick::auto(&sv.prefs) {
            "" if self.shelf => "same",
            mode => mode,
        }
    }

    /// Continue Watching's way in (the og's): a half-watched film or episode opens its streams to go on. An episode's
    /// show is looked up meanwhile, so the next one can follow it (`series`, filled when it comes).
    pub fn resume(item: &crate::addon::Item, sv: &Services) -> Streams {
        let show_id = item.id.split(':').next().unwrap_or("").to_string();
        let parts: Vec<&str> = item.id.split(':').collect();
        let episode = match (item.kind.as_str(), parts.get(1), parts.get(2)) {
            ("series", Some(se), Some(ep)) => format!("S{se}E{ep} \u{b7} {}", item.name),
            _ => String::new(),
        };
        let watch = Watch { kind: item.kind.clone(), id: item.id.clone(), name: item.name.clone(), poster: item.poster.clone(), back: item.background.clone() };
        let mut me = Streams::new(watch, &item.year, &episode, None, sv);
        if !episode.is_empty() {
            let (tx, rx) = channel();
            let show = crate::addon::Item { id: show_id, ..item.clone() };
            addon::fetch_meta(sv.agent.clone(), sv.addons.clone(), show, tx);
            me.show_rx = Some(rx);
        }
        me
    }

    /// A title the TV's home app (Shelf) sends to play (`{type, id, name, poster, background}`).
    pub fn from_shelf(t: &serde_json::Value, sv: &Services) -> Streams {
        let text = |k: &str| t[k].as_str().unwrap_or("").to_string();
        let kind = if t["type"].as_str() == Some("series") { "series" } else { "movie" };
        let watch = Watch { kind: kind.into(), id: text("id"), name: text("name"), poster: text("poster"), back: text("background") };
        // Opened as the app starts, before its add-ons are in: the streams are asked for once they are (see `pump`).
        let mut s = Streams { shelf: true, ..Streams::new(watch, "", "", None, sv) };
        if !sv.addons_in {
            // The request made with no add-ons would answer "all done" at once: it is dropped, and made again later.
            (s.rx, s.done) = (channel().1, false);
        }
        s
    }

    fn play_of(&self, i: usize) -> Play {
        let row = &self.rows[i];
        Play::new(self.watch.clone(), &self.episode, &row.stream, &row.addon, row.res, self.series.clone())
    }

    fn play_row(&mut self, i: usize, sv: &Services) -> Nav {
        self.played = true;
        let play = self.play_of(i);
        crate::play::remember(&self.watch.kind, &self.watch.id, &play.sig);
        Nav::Push(Box::new(PlayerScreen::new(play, sv)))
    }

    /// The card chose a row by itself: it starts coming in while the card says so.
    fn chose_by_itself(&mut self, i: Option<usize>, sv: &Services) {
        self.chosen = i.map(|i| (i, sv.now));
        if let Some(i) = i {
            crate::player::warm(&self.play_of(i), sv);
        }
    }
}

impl Screen for Streams {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Inherit
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        // The launch card is up: a press means the viewer chooses (Back still leaves).
        if self.launching(sv) && !matches!(b, Button::Back | Button::Exit) {
            self.touched = true;
            return Nav::Stay;
        }
        self.touched = true;
        if self.link.is_some() {
            self.link_key(b, sv);
            return Nav::Stay;
        }
        let shown = self.shown();
        let chips = self.chips_shown();
        match (self.focus, b) {
            (_, Button::Back | Button::Exit) => return if self.shelf { Nav::Quit } else { Nav::Pop },
            (Focus::Back, Button::Ok) => return if self.shelf { Nav::Quit } else { Nav::Pop },
            (Focus::Back, Button::Down) if chips => self.focus = Focus::Chip(1),
            (Focus::Back, Button::Down) if !shown.is_empty() => self.focus = Focus::Card(0),
            (Focus::Back | Focus::Card(_) | Focus::Chip(0), Button::Left) => return Nav::Rail,
            (Focus::Card(at), Button::Down) if at + 1 < shown.len() => self.focus = Focus::Card(at + 1),
            (Focus::Card(at), Button::Up) if at > 0 => self.focus = Focus::Card(at - 1),
            // Up from the first card goes to the chips, onto the one in force, or to the back button.
            (Focus::Card(_), Button::Up) if chips => self.focus = Focus::Chip(self.only.as_ref().and_then(|a| self.addons.iter().position(|x| x == a)).map_or(1, |i| i + 2)),
            (Focus::Card(_) | Focus::Chip(_), Button::Up) => self.focus = Focus::Back,
            (Focus::Card(at), Button::Ok) => {
                if let Some(row) = shown.get(at).map(|i| &self.rows[*i]) {
                    if !row.stream.link.is_empty() {
                        self.link = link::Link::new(&plain(&row.stream.name), &row.stream.link);
                    } else if row.stream.url.is_empty() {
                        self.notice = (row.stream.note.to_string(), sv.now + 4.0);
                    } else {
                        self.picked = true;
                        return self.play_row(shown[at], sv);
                    }
                }
            }
            (Focus::Chip(c), Button::Left) if c > 0 => self.focus = Focus::Chip(c - 1),
            (Focus::Chip(c), Button::Right) if c + 1 < self.addons.len() + 2 => self.focus = Focus::Chip(c + 1),
            (Focus::Chip(_), Button::Down) if !shown.is_empty() => self.focus = Focus::Card(0),
            (Focus::Chip(0), Button::Ok) => self.ask_again(sv),
            (Focus::Chip(c), Button::Ok) => {
                self.only = if c == 1 { None } else { self.addons.get(c - 2).cloned() };
                self.scroll = 0.0;
            }
            _ => {}
        }
        self.follow();
        Nav::Stay
    }

    fn wants(&mut self, sv: &Services) -> Nav {
        // Settings › Streams › Play by itself: after a short wait, or once every add-on has answered. Any press
        // before then means the viewer is choosing; it is never made again on the way back to this list.
        // Back from a stand-in clip (not the film): the next best plays when the pick was made here by itself, as the
        // web player's briefCheck does; a stream chosen by hand leaves the list to the viewer, with a word.
        if let Some(url) = self.played.then(|| launch::take_brief(&self.watch.id)).flatten() {
            self.played = false;
            self.failed.push(url);
            if !self.touched && !self.auto_mode(sv).is_empty() && self.failed.len() <= launch::MOST_NEXT {
                self.chose_by_itself(self.auto_row(self.auto_mode(sv)), sv);
                self.retry = self.chosen.is_some();
            }
            if self.chosen.is_none() {
                self.notice = ("That stream was not ready yet: choose another".into(), sv.now + 5.0);
            }
            return Nav::Stay;
        }
        // Back from what Shelf sent to play: straight back to Shelf, past this list.
        if self.shelf && self.played {
            return Nav::Quit;
        }
        let mode = self.auto_mode(sv);
        let opened = *self.opened.get_or_insert(sv.now);
        // The card has said what it chose: now it plays (unless the viewer took over meanwhile).
        if let Some((i, at)) = self.chosen {
            if self.touched || sv.now - at < launch::SAY_CHOSEN {
                if self.touched {
                    self.chosen = None;
                    crate::player::cool();
                }
                return Nav::Stay;
            }
            self.chosen = None;
            crate::log("streams: playing the best stream by itself");
            return self.play_row(i, sv);
        }
        if mode.is_empty() || self.picked || self.touched || !(self.done || sv.now - opened >= crate::pick::wait(&sv.prefs)) {
            return Nav::Stay;
        }
        self.picked = true;
        self.chose_by_itself(self.auto_row(mode), sv);
        Nav::Stay
    }

    fn update(&mut self, dt: f32, sv: &Services) -> bool {
        // While add-ons are still answering their chips spin.
        crate::ui::spring(&mut self.scroll, &mut self.glide, self.target, crate::ui::GLIDE, dt) | (sv.now < self.notice.1) | self.pics.busy(sv.now) | !self.done | (!self.picked && !self.touched && !self.auto_mode(sv).is_empty()) | self.chosen.is_some()
    }

    fn pump(&mut self, r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        // The show of a Continue Watching episode came: the next episode can follow, the hero names the episode.
        if let Some(Ok(answer)) = self.show_rx.as_ref().map(|rx| rx.try_recv()) {
            self.show_rx = None;
            if let Some(meta) = answer {
                if let Some(e) = meta.episodes.iter().find(|e| e.id == self.watch.id) {
                    self.episode = format!("S{}E{} \u{b7} {}", e.season, e.number, e.title);
                }
                if self.watch.back.is_empty() && !meta.item.background.is_empty() {
                    self.watch.back = meta.item.background.clone();
                    self.pics.want(BACKDROP, &self.watch.back, (1280.0 * sv.s) as u32, (720.0 * sv.s) as u32);
                }
                self.series = Some(Arc::new(Series { episodes: meta.episodes }));
            }
        }
        let mut changed = self.pics.pump(r, sv.now, sv.frame);
        if self.shelf && !self.done && self.asked.is_empty() && sv.addons_in {
            self.ask_again(sv);
        }
        while let Ok(reply) = self.rx.try_recv() {
            changed = true;
            match reply {
                StreamReply::Done => (self.done, self.waiting) = (true, 0),
                StreamReply::From(addon, streams) => {
                    self.waiting = self.waiting.saturating_sub(1);
                    if let Some(a) = self.asked.iter_mut().find(|a| a.0 == addon && a.1.is_none()) {
                        a.1 = Some(streams.len());
                    }
                    if streams.is_empty() {
                        continue;
                    }
                    let focused = match self.focus {
                        Focus::Card(at) => self.shown().get(at).map(|i| self.rows[*i].stream.url.clone()),
                        Focus::Chip(_) | Focus::Back => None,
                    };
                    self.addons.push(addon.clone());
                    for stream in streams {
                        let row = look::row_of(stream, &addon);
                        self.rows.push(row);
                    }
                    // Rows that cannot play here go to the end; the rest keep the order they came in or the one chosen in Settings.
                    self.reorder(sv);
                    if let Some(url) = focused.filter(|u| !u.is_empty()) {
                        let shown = self.shown();
                        self.focus = Focus::Card(shown.iter().position(|i| self.rows[*i].stream.url == url).unwrap_or(0));
                    }
                    // Until the viewer moves, the focus goes to the release they chose last time.
                    if let (false, Some(sig)) = (self.touched, &self.last) {
                        let shown = self.shown();
                        if let Some(at) = shown.iter().position(|i| self.rows[*i].addon == sig.addon && !self.rows[*i].stream.url.is_empty() && crate::play::matches(&self.rows[*i].stream, sig)) {
                            self.focus = Focus::Card(at);
                        }
                    }
                    self.follow();
                }
            }
        }
        changed
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        // The launch card covers the whole list: painting the list under it every frame doubled what a TV's GPU
        // fills while the card's bar and spinner run.
        if self.launching(sv) {
            return self.paint_launch(r, t, sv);
        }
        self.paint(r, t, sv);
        self.draw_link(r, t, sv.s);
    }

    fn pointed(&mut self, sv: &Services) -> bool {
        // A move of the pointer over the launch card is the viewer taking over, as a press is; not in its first moments
        // (the window's own first pointer report, or the pointer still showing from the app that opened this one).
        if self.launching(sv) && self.opened.is_some_and(|at| sv.now - at > 1.5) {
            self.touched = true;
            return true;
        }
        false
    }

    fn close(&mut self, r: &mut Renderer) {
        self.pics.close(r);
        // Back while the card said what it chose: what was fetched for it goes.
        if self.chosen.is_some() {
            crate::player::cool();
        }
    }

    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        let n = crate::point::n(id) as usize;
        let to = match crate::point::zone(id) {
            _ if self.link.is_some() => return false,
            CARD if n < self.shown().len() => Focus::Card(n),
            CHIP if n < self.addons.len() + 2 => Focus::Chip(n),
            BACK => Focus::Back,
            _ => return false,
        };
        let changed = to != self.focus;
        self.focus = to;
        changed
    }
}

/// The pointer spots: the rows, the tabs over them, Check again on a link's code.
const CARD: u64 = 1;
const CHIP: u64 = 2;
pub(super) const RECHECK: u64 = 3;
const BACK: u64 = 4;

#[cfg(test)]
mod tests {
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
}
