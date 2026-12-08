//! The guide, as the web player has it on a TV: what the add-ons' live and
//! event catalogs say is on now and later, in lanes by sport or channel group
//! along a time line. A catalog counts as a schedule when something on its
//! first page has a start time or is live.
use crate::addon::{self, Item};
use crate::detail::Detail;
use crate::render::{Renderer, BLACK, WHITE};
use crate::text::{Text, MONO, REGULAR, SEMIBOLD};
use crate::theme;
use crate::ui::{px, Button, Nav, Screen, Services, CONTENT_X};
use serde_json::Value;
use std::sync::mpsc::{channel, Receiver};

/// The og's guide on a TV: the group names' column, an hour's width, a lane, where the lanes start (under the
/// 48 px ruler at 136).
const LABEL: f32 = 220.0;
const HOUR: f32 = 300.0;
const LANE: f32 = 92.0;
const TOP: f32 = 184.0;
const RULER: f32 = 136.0;
const RED: crate::render::Color = [229, 9, 20, 255];

/// When something starts (ms since 1970): `released` with a time, or "2026-11-25 19:30" in `releaseInfo` or `time`.
pub fn start(m: &Value) -> Option<f64> {
    let parse = |s: &str| -> Option<f64> {
        let s = s.trim().trim_end_matches(['Z', 'z']).trim_end_matches(" UTC").trim_end_matches(" GMT").trim_end_matches("UTC").trim();
        let (d, t) = s.split_once(['T', ' '])?;
        let d: Vec<i64> = d.split('-').map(|x| x.parse().ok()).collect::<Option<_>>()?;
        let t: Vec<i64> = t.split('.').next()?.split(':').map(|x| x.parse().ok()).collect::<Option<_>>()?;
        let (&[y, mo, da], &[h, mi, ..]) = (&d[..], &t[..]) else { return None };
        let sec = t.get(2).copied().unwrap_or(0);
        // Days from 1970 by the civil calendar.
        let (yy, mm) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
        let era = yy.div_euclid(400);
        let yoe = yy - era * 400;
        let doy = (153 * mm + 2) / 5 + da - 1;
        let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
        Some(((days * 86400 + h * 3600 + mi * 60 + sec) * 1000) as f64)
    };
    let released = m["released"].as_str().filter(|r| r.len() >= 16 && r.as_bytes().get(10).is_some_and(|c| *c == b'T')).and_then(|r| parse(&r[..r.find(['+']).unwrap_or(r.len())]));
    released.or_else(|| [&m["releaseInfo"], &m["time"]].into_iter().filter_map(|v| v.as_str()).find_map(|s| s.contains(':').then(|| parse(s)).flatten()))
}

pub fn is_live(m: &Value) -> bool {
    m["isLive"] == true || (m["releaseInfo"].as_str().is_some_and(|r| r.chars().filter(|c| c.is_alphanumeric()).collect::<String>().eq_ignore_ascii_case("live")) && start(m).is_none())
}

/// How long it runs, in minutes: its own runtime, else what its sport usually takes.
pub fn minutes(m: &Value) -> f64 {
    let r = m["runtime"].as_str().map(str::to_string).or(m["runtime"].as_u64().map(|n| n.to_string())).unwrap_or_default();
    if let Ok(n) = r.trim().parse::<f64>() {
        return n;
    }
    let num = |unit: char| r.split(unit).next().and_then(|p| p.split_whitespace().last()).and_then(|n| n.parse::<f64>().ok());
    if r.contains('h') || r.contains("min") {
        return num('h').unwrap_or(0.0) * 60.0 + if r.contains('m') { num('m').unwrap_or(0.0) } else { 0.0 };
    }
    let sport = m["genre"].as_str().or(m["genres"][0].as_str()).unwrap_or("").to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| sport.contains(w));
    if has(&["american football", "nfl", "ncaaf"]) { 210.0 } else if has(&["baseball", "mlb"]) || has(&["fight", "ufc", "boxing", "mma", "wwe"]) { 180.0 } else if has(&["basketball", "nba", "hockey", "nhl", "tennis"]) { 150.0 } else if has(&["cricket"]) { 240.0 } else if has(&["golf"]) { 300.0 } else if has(&["motorsport", "formula", "f1", "nascar", "motogp"]) { 120.0 } else if has(&["rugby"]) { 110.0 } else if has(&["football", "soccer", "league", "liga", "cup", "uefa", "premier"]) { 115.0 } else { 120.0 }
}

pub fn group(m: &Value) -> String {
    let g = m["genre"].as_str().or(m["genres"][0].as_str()).unwrap_or("").trim().to_string();
    if g.is_empty() { "Other".into() } else { g }
}

#[derive(Clone)]
pub struct Slot {
    pub item: Item,
    pub start: f64,
    pub end: f64,
    pub live: bool,
}

/// The window's items grouped, each group in lanes where nothing overlaps; groups with something live first.
pub fn build(raw: &[(Value, usize)], now: f64) -> Vec<(String, Vec<Vec<Slot>>)> {
    let mut items: Vec<(String, Slot, bool)> = Vec::new();
    for (m, addon_ix) in raw {
        let Some(id) = m["id"].as_str() else { continue };
        let (st, live) = (start(m), is_live(m));
        if st.is_none() && !live {
            continue;
        }
        if let Some(prev) = items.iter().position(|x| x.1.item.id == id) {
            if items[prev].2 || st.is_none() {
                continue;
            }
            items.remove(prev);
        }
        let dur = minutes(m) * 60_000.0;
        let (s, mut e) = st.map_or((now - 90.0 * 60_000.0, now + 60.0 * 60_000.0), |s| (s, s + dur));
        if live {
            e = e.max(now + 15.0 * 60_000.0);
        }
        let Some(item) = addon::item_of(m, *addon_ix) else { continue };
        items.push((group(m), Slot { item, start: s, end: e, live }, st.is_some()));
    }
    items.retain(|x| x.1.end > now && x.1.start < now + 48.0 * 3_600_000.0);
    let mut groups: Vec<(String, Vec<Slot>)> = Vec::new();
    for (g, slot, _) in items {
        match groups.iter_mut().find(|x| x.0 == g) {
            Some(x) => x.1.push(slot),
            None => groups.push((g, vec![slot])),
        }
    }
    let mut out: Vec<(String, Vec<Vec<Slot>>, bool, f64)> = groups.into_iter().map(|(name, mut list)| {
        list.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.item.name.cmp(&b.item.name)));
        let (live, first) = (list.iter().any(|s| s.live), list[0].start);
        let mut lanes: Vec<Vec<Slot>> = Vec::new();
        for s in list {
            match lanes.iter_mut().find(|l| l.last().is_some_and(|x| x.end <= s.start)) {
                Some(l) => l.push(s),
                None => lanes.push(vec![s]),
            }
        }
        (name, lanes, live, first)
    }).collect();
    out.sort_by(|a, b| b.2.cmp(&a.2).then(a.3.total_cmp(&b.3)));
    out.into_iter().map(|(n, l, _, _)| (n, l)).collect()
}

pub struct Guide {
    rx: Option<Receiver<Vec<(Value, usize)>>>,
    raw: Vec<(Value, usize)>,
    /// Every lane (group name on its first), flattened.
    lanes: Vec<(String, Vec<Slot>)>,
    at: (usize, usize),
    from: f64,
    scroll: (f32, f32),
    glide: (f32, f32),
    status: String,
    /// The pointer gave the focus to a block: the guide stays where it is.
    held: bool,
}

fn now_ms() -> f64 {
    crate::addonlist::now_ms()
}

/// Whether any add-on has a schedule (the og shows Guide on the rail only then): answered once, in the background.
pub fn scan(sv: &Services) -> std::sync::mpsc::Receiver<bool> {
    let (tx, rx) = channel();
    let jobs: Vec<(String, String, String)> = sv.addons.iter().flat_map(|a| a.browsable().into_iter().filter(|(t, _, _)| !matches!(t.as_str(), "movie" | "series" | "anime")).map(move |(t, id, _)| (a.base.clone(), t, id))).collect();
    let agent = sv.agent.clone();
    std::thread::spawn(move || {
        crate::ui::background();
        let found = jobs.iter().any(|(base, kind, id)| {
            addon::get_json(&agent, &format!("{base}/catalog/{}/{}.json", addon::url_part(kind), addon::url_part(id)))
                .is_some_and(|d| d["metas"].as_array().is_some_and(|m| m.iter().any(|m| start(m).is_some() || is_live(m))))
        });
        let _ = tx.send(found);
    });
    rx
}

impl Guide {
    pub fn new(sv: &Services) -> Guide {
        let (tx, rx) = channel();
        let jobs: Vec<(String, String, String, usize)> = sv.addons.iter().enumerate().flat_map(|(i, a)| a.browsable().into_iter().filter(|(t, _, _)| !matches!(t.as_str(), "movie" | "series" | "anime")).map(move |(t, id, _)| (a.base.clone(), t, id, i))).collect();
        let agent = sv.agent.clone();
        std::thread::spawn(move || {
            let mut raw = Vec::new();
            for (base, kind, id, ix) in jobs {
                let Some(d) = addon::get_json(&agent, &format!("{base}/catalog/{}/{}.json", addon::url_part(&kind), addon::url_part(&id))) else { continue };
                let metas = d["metas"].as_array().cloned().unwrap_or_default();
                if metas.iter().any(|m| start(m).is_some() || is_live(m)) {
                    raw.extend(metas.into_iter().map(|m| (m, ix)));
                }
            }
            let _ = tx.send(raw);
        });
        Guide { rx: Some(rx), raw: Vec::new(), lanes: Vec::new(), at: (0, 0), from: 0.0, glide: (0.0, 0.0), scroll: (0.0, 0.0), status: "Looking for what is on\u{2026}".into(), held: false }
    }

    fn rebuild(&mut self) {
        let now = now_ms();
        let half = 30.0 * 60_000.0;
        self.from = (now / half).floor() * half - half;
        self.lanes = build(&self.raw, now).into_iter().flat_map(|(g, lanes)| lanes.into_iter().enumerate().map(move |(i, l)| (if i == 0 { g.clone() } else { String::new() }, l))).collect();
        self.status = if self.lanes.is_empty() { "Nothing on now or later from your add-ons.".into() } else { String::new() };
        // The first thing on now.
        self.at = (0, self.lanes.first().map_or(0, |l| l.1.iter().position(|s| s.end > now).unwrap_or(0)));
    }

    fn x(&self, t: f64) -> f32 {
        LABEL + ((t.max(self.from) - self.from) / 3_600_000.0) as f32 * HOUR
    }

    /// In the lane above or below: the block that overlaps the lit one most, else the nearest.
    fn pick(&self, lane: usize) -> usize {
        let Some(cur) = self.lanes.get(self.at.0).and_then(|l| l.1.get(self.at.1)) else { return 0 };
        let row = &self.lanes[lane].1;
        let over = |s: &Slot| cur.end.min(s.end) - cur.start.max(s.start);
        (0..row.len()).max_by(|a, b| over(&row[*a]).total_cmp(&over(&row[*b]))).unwrap_or(0)
    }
}

impl Screen for Guide {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Here(crate::rail::Entry::Guide)
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        self.held = false;
        let (lane, ix) = self.at;
        let len = self.lanes.get(lane).map_or(0, |l| l.1.len());
        match b {
            Button::Back | Button::Exit => return Nav::Pop,
            Button::Left if ix > 0 => self.at.1 -= 1,
            Button::Left => return Nav::Rail,
            Button::Right if ix + 1 < len => self.at.1 += 1,
            Button::Up if lane > 0 => self.at = (lane - 1, self.pick(lane - 1)),
            Button::Down if lane + 1 < self.lanes.len() => self.at = (lane + 1, self.pick(lane + 1)),
            Button::Ok => {
                if let Some(s) = self.lanes.get(lane).and_then(|l| l.1.get(ix)) {
                    return Nav::Push(Box::new(Detail::new(s.item.clone(), sv)));
                }
            }
            _ => {}
        }
        Nav::Stay
    }

    fn update(&mut self, dt: f32, _sv: &Services) -> bool {
        // Keep the lit block in view, its lane under the ruler.
        let Some(s) = self.lanes.get(self.at.0).and_then(|l| l.1.get(self.at.1)).filter(|_| !self.held) else { return false };
        let x0 = self.x(s.start) - LABEL;
        // The og's window starts half an hour before now and stays put while the lit block shows.
        let tx = if x0 < self.scroll.0 { (x0 - HOUR / 2.0).max(0.0) } else if x0 > self.scroll.0 + 1920.0 - CONTENT_X - LABEL - HOUR { x0 - HOUR } else { self.scroll.0 };
        let ty = (self.at.0 as f32 * LANE - 600.0).max(0.0).max(0.0);
        let ty = if self.at.0 as f32 * LANE < self.scroll.1 { self.at.0 as f32 * LANE } else { ty.max(self.scroll.1.min(self.at.0 as f32 * LANE)) };
        crate::ui::spring(&mut self.scroll.0, &mut self.glide.0, tx, crate::ui::GLIDE, dt) | crate::ui::spring(&mut self.scroll.1, &mut self.glide.1, ty, crate::ui::GLIDE, dt)
    }

    fn pump(&mut self, _r: &mut Renderer, _t: &mut Text, _sv: &Services) -> bool {
        let Some(raw) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) else { return false };
        (self.rx, self.raw) = (None, raw);
        self.rebuild();
        true
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        let now = now_ms();
        theme::header(r, t, s, "", "Guide");
        // `.g-sub`: the day and the time.
        let sub = format!("{} \u{b7} {}", crate::ui::weekday(), crate::ui::wall_clock(0)).to_uppercase();
        t.draw(r, MONO, px(15.0, s), CONTENT_X * s, (101.0 + 15.1) * s, &sub, theme::INK2);
        if !self.status.is_empty() {
            t.draw(r, REGULAR, px(20.0, s), CONTENT_X * s, (TOP + 60.0) * s, &self.status, theme::INK2);
            return;
        }
        let ox = CONTENT_X - self.scroll.0;
        let lanes_x = CONTENT_X + LABEL;
        r.clip(Some([lanes_x * s, TOP * s, (1920.0 - lanes_x) * s, (1080.0 - TOP) * s]));
        // Now: a red line through the lanes, behind the blocks (`.g-now`, z-index -1).
        let nx = ox + self.x(now) - CONTENT_X;
        r.fill((nx - 1.0) * s, TOP * s, 2.0 * s, 1080.0 * s, RED);
        for (li, (_, lane)) in self.lanes.iter().enumerate() {
            let y = TOP + li as f32 * LANE - self.scroll.1;
            if !(TOP - LANE..1080.0).contains(&y) {
                continue;
            }
            for (bi, slot) in lane.iter().enumerate() {
                let (x0, x1) = (ox + self.x(slot.start) - CONTENT_X, ox + self.x(slot.end) - CONTENT_X);
                if x1 < lanes_x || x0 > 1920.0 {
                    continue;
                }
                let lit = self.at == (li, bi);
                let w = (x1 - x0 - 6.0).max(40.0);
                // `.gblock`: grey, 12 px corners; on now, a red edge inside its left; lit, lighter in a white ring.
                r.rrect(x0 * s, (y + 6.0) * s, w * s, 80.0 * s, 12.0 * s, if lit { theme::L3 } else { theme::L2 });
                // The part of the block on screen: its words fit there (`overflow: hidden`), never past its edges.
                let (vis_l, vis_r) = (x0.max(lanes_x), (x0 + w).min(1920.0));
                if slot.live {
                    // `box-shadow: inset 3px 0 0 red`: a red edge inside its left side.
                    r.rrect(vis_l * s, (y + 9.0) * s, 3.0 * s, 74.0 * s, 1.5 * s, RED);
                }
                if lit {
                    r.ring((x0 - 3.0) * s, (y + 3.0) * s, (w + 6.0) * s, 86.0 * s, 15.0 * s, 3.0 * s, WHITE);
                }
                let (left, right, top) = (x0.max(lanes_x), (x0 + w).min(1880.0), (y + 6.0).max(TOP));
                crate::point::spot(left * s, top * s, (right - left) * s, (y + 86.0 - top) * s, crate::point::id(1, crate::point::pair(li, bi)));
                let tx = vis_l + 14.0;
                let room = vis_r - tx - 14.0;
                if room < 24.0 {
                    continue;
                }
                let name = t.ellipsis(SEMIBOLD, px(17.0, s), &slot.item.name, room * s, false);
                // Name and time stand in the block's middle (`.gb-in`: 20 + 4 + 17).
                let cy = y + 6.0 + 40.0 - 20.5;
                t.draw(r, SEMIBOLD, px(17.0, s), tx * s, (cy + 16.6) * s, &name, WHITE);
                if slot.live {
                    r.rrect(tx * s, (cy + 28.0) * s, 8.0 * s, 8.0 * s, 4.0 * s, RED);
                    t.draw(r, MONO, px(13.0, s), (tx + 15.0) * s, (cy + 24.0 + 13.1) * s, "Live", theme::INK2);
                } else {
                    let when = format!("{} \u{2013} {}", crate::ui::clock_at(slot.start), crate::ui::clock_at(slot.end));
                    let when = t.ellipsis(MONO, px(13.0, s), &when, room * s, false);
                    t.draw(r, MONO, px(13.0, s), tx * s, (cy + 24.0 + 13.1) * s, &when, theme::INK2);
                }
            }
        }
        r.clip(None);
        // The ruler (`.g-ruler`): every half hour, a hairline and its time; "Now" in a red pill.
        r.fill(lanes_x * s, RULER * s, (1920.0 - lanes_x) * s, 48.0 * s, BLACK);
        r.clip(Some([lanes_x * s, RULER * s, (1920.0 - lanes_x) * s, 48.0 * s]));
        let tw = t.width(MONO, px(13.0, s), "Now") / s + 18.0;
        let mut tm = self.from;
        while self.x(tm) - self.scroll.0 < 1920.0 {
            let x = ox + self.x(tm) - CONTENT_X;
            r.fill(x * s, RULER * s, (1.0 * s).max(1.0), 48.0 * s, theme::HAIR);
            // A time under the Now tag keeps its tick, not its words (the og's rule, and wherever its words would
            // run under the tag).
            let words = crate::ui::clock_at(tm);
            let ww = t.width(MONO, px(14.0, s), &words) / s;
            let under = x + 8.0 < nx + tw / 2.0 + 6.0 && x + 8.0 + ww > nx - tw / 2.0 - 6.0;
            if !(x > nx - 40.0 && x < nx + 110.0) && !under {
                t.draw(r, MONO, px(14.0, s), (x + 8.0) * s, (RULER + 15.0 + 14.1) * s, &words, theme::INK2);
            }
            tm += 30.0 * 60_000.0;
        }
        r.rrect((nx - tw / 2.0) * s, (RULER + 10.0) * s, tw * s, 26.0 * s, 13.0 * s, RED);
        t.draw(r, MONO, px(13.0, s), (nx - tw / 2.0 + 9.0) * s, (RULER + 10.0 + 17.5) * s, "Now", WHITE);
        r.clip(None);
        r.fill(CONTENT_X * s, (TOP - 1.0) * s, (1920.0 - CONTENT_X) * s, (1.0 * s).max(1.0), theme::HAIR);
        // The groups' names on the left (`.g-label`: 20 px, 650).
        r.fill(0.0, TOP * s, lanes_x * s, 1080.0 * s, BLACK);
        crate::point::cover(0.0, TOP * s, lanes_x * s, 1080.0 * s);
        for (li, (name, _)) in self.lanes.iter().enumerate() {
            let y = TOP + li as f32 * LANE - self.scroll.1;
            if !name.is_empty() && (TOP - 10.0..1080.0).contains(&y) {
                let n = t.ellipsis(SEMIBOLD, px(20.0, s), name, (LABEL - 16.0) * s, false);
                t.draw(r, SEMIBOLD, px(20.0, s), CONTENT_X * s, (y + 46.0 + 7.5) * s, &n, WHITE);
            }
        }
    }

    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        let at = crate::point::unpair(crate::point::n(id));
        if at == self.at || self.lanes.get(at.0).is_none_or(|l| at.1 >= l.1.len()) {
            return false;
        }
        (self.at, self.held) = (at, true);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_schedule_is_read_and_put_in_lanes() {
        let at = start(&json!({ "releaseInfo": "2026-11-25 19:30" })).unwrap();
        assert_eq!(at, start(&json!({ "released": "2026-11-25T19:30:00.000Z" })).unwrap());
        assert_eq!(at, 1_795_635_000_000.0);
        assert!(start(&json!({ "releaseInfo": "2026" })).is_none());
        assert!(is_live(&json!({ "releaseInfo": "🔴 LIVE" })));
        assert_eq!(minutes(&json!({ "genre": "Cricket" })), 240.0);
        assert_eq!(minutes(&json!({ "runtime": "1h 45m" })), 105.0);
        let now = at;
        let m = |id: &str, g: &str, when: &str| (json!({ "id": id, "name": id, "type": "tv", "genre": g, "releaseInfo": when, "poster": "p" }), 0usize);
        let raw = vec![m("a", "Football", "2026-11-25 19:30"), m("b", "Football", "2026-11-25 20:00"), m("c", "Football", "2026-11-25 22:00"), m("d", "Tennis", "2026-11-25 23:00"), (json!({ "id": "e", "name": "e", "type": "tv", "genre": "Tennis", "isLive": true }), 0)];
        let g = build(&raw, now);
        // Tennis has something live: it comes first. Football's overlapping two take two lanes; the late one joins the first.
        assert_eq!(g[0].0, "Tennis");
        let fb = &g[1].1;
        assert_eq!(fb.iter().map(|l| l.iter().map(|s| s.item.id.as_str()).collect::<String>()).collect::<Vec<_>>(), ["ac", "b"]);
    }
}
