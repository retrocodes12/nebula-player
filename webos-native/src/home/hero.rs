//! What the hero shows: a title's words, its logo and its picture, changed
//! together. The next title's words wait for its picture and logo (a short while
//! at most) and the picture is held back for them, so the hero never names one
//! film over another's picture; a picture or logo that cannot be had does not
//! hold them, and a picture that never comes lets the old one fade out.
use super::*;

#[derive(Default)]
pub(super) struct Hero {
    /// When the focus last moved: the hero follows once it has rested.
    pub(super) since: f32,
    pub(super) shown: Option<(usize, usize)>,
    pub(super) title: Vec<String>,
    pub(super) desc: Vec<String>,
    /// The line under the title, Nuvio's way ("Movie • Action • 1h 40m • 2026"), and the IMDb rating.
    pub(super) facts: String,
    pub(super) imdb: String,
    /// The title on show: (kind, id), and whether it is a half-watched one (the og's hero then offers Resume alone).
    pub(super) item: (String, String),
    pub(super) cw: bool,
    /// It is in My List (`App` reads the list for it each frame).
    pub(super) listed: bool,
    pub(super) text_at: f32,
    pub(super) serial: u64,
    /// The next title's words, waiting for its picture (`hero.rs`), and the showing of the words now up.
    pub(super) waiting: Option<Waiting>,
    pub(super) words_serial: u64,
    /// The picture of words that went up without it: (showing, address, since).
    pub(super) late: Option<(u64, String, f32)>,
    pub(super) tex: u32,
    pub(super) old: u32,
    pub(super) tex_at: f32,
    /// Each picture's width over its height (the og cuts it to the hero's shape, `object-fit: cover`).
    pub(super) tex_k: f32,
    pub(super) old_k: f32,
}

impl Hero {
    /// How much the old picture shows: all of it under a new one, fading out when no new one came.
    pub(super) fn old_alpha(&self, now: f32) -> f32 {
        if self.tex != 0 { 1.0 } else { 1.0 - ((now - self.tex_at) / 0.4).clamp(0.0, 1.0) }
    }
}

/// The words of the next title, waiting for its picture.
pub(super) struct Waiting {
    title: Vec<String>,
    desc: Vec<String>,
    facts: String,
    imdb: String,
    item: (String, String),
    cw: bool,
    serial: u64,
    since: f32,
    /// The title has a logo: the words wait for it too (else its name shows, then the logo takes its place).
    logo: bool,
    /// The title has a picture to wait for; it, once come (held back until the words go up); either could not be had.
    art: bool,
    art_url: String,
    logo_url: String,
    pub(super) pic: u32,
    pub(super) pic_k: f32,
    pub(super) pic_missed: bool,
    pub(super) logo_missed: bool,
}

impl Waiting {
    pub(super) fn serial(&self) -> u64 {
        self.serial
    }
}

/// The longest the words wait for their picture.
const WORDS_WAIT: f32 = 1.2;
/// How long a picture that came too late for its words is still put up.
const LATE_WAIT: f32 = 8.0;

impl Home {
    /// The hero takes `item` (the focused card's, or the carousel's, `id`): its picture and logo are asked for, and
    /// its words go up with the picture.
    pub(super) fn show_in_hero(&mut self, item: &Item, id: (usize, usize), t: &mut Text) {
        let s = self.s;
        self.hero.shown = Some(id);
        self.hero.serial += 1;
        let words = Waiting {
            title: t.wrap(crate::text::BOLD, px(crate::theme::DISPLAY, s), &item.name, 840.0 * s, 2),
            desc: t.wrap(REGULAR, px(20.0, s), &item.description, 702.0 * s, 3),
            facts: draw::og_facts(item, id.0 == usize::MAX),
            imdb: item.rating.clone(),
            item: (item.kind.clone(), item.id.clone()),
            cw: !item.note.is_empty(),
            serial: self.hero.serial,
            since: self.now,
            logo: !item.logo.is_empty(),
            art: false,
            art_url: String::new(),
            logo_url: item.logo.clone(),
            pic: 0,
            pic_k: 16.0 / 9.0,
            pic_missed: false,
            logo_missed: false,
        };
        // No backdrop: the poster, cut to fill the same place (never an empty band).
        let art = if item.background.is_empty() { &item.poster } else { &item.background };
        if !art.is_empty() {
            self.pics.want(HERO_KEY | self.hero.serial, art, (1138.0 * s) as u32, (640.0 * s) as u32);
        }
        // Words that were still waiting are let go, with the picture they had been given.
        if let Some(gone) = self.hero.waiting.take().filter(|w| w.pic != 0) {
            self.gone.push(gone.pic);
        }
        self.hero.waiting = Some(Waiting { art: !art.is_empty(), art_url: art.clone(), ..words });
        self.hero.late = None;
        // The title's logo in place of its name, when its add-on names one.
        self.feat.logo_key = featured::LOGO_KEY | self.hero.serial;
        if !item.logo.is_empty() {
            self.pics.want_logo(self.feat.logo_key, &item.logo, (560.0 * s) as u32, (170.0 * s) as u32);
        }
    }

    /// Every frame: words whose picture has come (or that have waited long enough) go up.
    pub(super) fn hero_words(&mut self) {
        self.ask_hero_again();
        let (h, f) = (&self.hero, &self.feat);
        let ready = h.waiting.as_ref().is_some_and(|w| {
            let picture = !w.art || w.pic != 0 || w.pic_missed;
            let logo = !w.logo || w.logo_missed || f.logo != 0 && f.logo_for == featured::LOGO_KEY | w.serial;
            picture && logo || self.now - w.since > WORDS_WAIT
        });
        if let Some(words) = self.hero.waiting.take_if(|_| ready) {
            self.words_up(words);
        }
    }

    /// The hero's picture and logo are asked for again every frame until they come: asked once, they waited
    /// behind the posters asked after them and were dropped as stale, and the hero kept the picture before.
    fn ask_hero_again(&mut self) {
        let s = self.s;
        let (h, f, pics) = (&mut self.hero, &self.feat, &self.pics);
        if let Some(w) = &h.waiting {
            if w.art && w.pic == 0 && !w.pic_missed {
                pics.want(HERO_KEY | w.serial, &w.art_url, (1138.0 * s) as u32, (640.0 * s) as u32);
            }
            if w.logo && !w.logo_missed && f.logo_for != featured::LOGO_KEY | w.serial {
                pics.want_logo(featured::LOGO_KEY | w.serial, &w.logo_url, (560.0 * s) as u32, (170.0 * s) as u32);
            }
        }
        // Words that went up without their picture still get it when it comes (for a while).
        h.late = h.late.take().filter(|(serial, _, at)| *serial == h.serial && self.now - at < LATE_WAIT);
        if let Some((serial, url, _)) = &h.late {
            pics.want(HERO_KEY | serial, url, (1138.0 * s) as u32, (640.0 * s) as u32);
        }
    }

    fn words_up(&mut self, w: Waiting) {
        (self.hero.item, self.hero.cw) = (w.item.clone(), w.cw);
        let now = self.now;
        if w.art && w.pic == 0 && !w.pic_missed {
            self.hero.late = Some((w.serial, w.art_url.clone(), now));
        }
        let h = &mut self.hero;
        (h.title, h.desc, h.facts, h.imdb, h.words_serial, h.text_at) = (w.title, w.desc, w.facts, w.imdb, w.serial, now);
        if w.pic != 0 {
            self.picture_up(w.pic, w.pic_k);
        } else if h.tex != 0 {
            // No picture of its own (yet, or ever): the one of the title before fades out rather than stay under it.
            if h.old != 0 {
                self.gone.push(h.old);
            }
            (h.old, h.old_k, h.tex, h.tex_at) = (h.tex, h.tex_k, 0, now);
        }
    }

    /// A picture goes up over the one before, which fades out under it.
    pub(super) fn picture_up(&mut self, tex: u32, k: f32) {
        let h = &mut self.hero;
        h.late = None;
        // Under it: the picture on show, or (none on show) the one still fading out.
        if h.tex != 0 {
            if h.old != 0 {
                self.gone.push(h.old);
            }
            (h.old, h.old_k) = (h.tex, h.tex_k);
        }
        (h.tex, h.tex_k, h.tex_at) = (tex, k, self.now);
    }

    /// A picture that could not be had: the hero's own, or its logo.
    pub(super) fn hero_missed(&mut self, key: u64, stale: bool) {
        // Dropped as stale: asked again next frame.
        if stale {
            return;
        }
        let serial = self.hero.serial;
        if key == HERO_KEY | serial {
            self.hero.late = None;
        }
        let Some(w) = self.hero.waiting.as_mut().filter(|w| w.serial == serial) else { return };
        if key == HERO_KEY | serial {
            w.pic_missed = true;
        } else if key == featured::LOGO_KEY | serial {
            w.logo_missed = true;
        }
    }

    /// The logo of the words on show, when it has come: its texture, its size and how far its own fade has come.
    pub(super) fn hero_logo(&self) -> Option<(u32, (u32, u32), f32)> {
        let f = &self.feat;
        (f.logo != 0 && f.logo_for == featured::LOGO_KEY | self.hero.words_serial).then(|| (f.logo, f.logo_wh, ((self.now - f.logo_at) / 0.22).clamp(0.0, 1.0)))
    }
}
