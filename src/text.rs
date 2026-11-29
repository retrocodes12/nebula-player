//! Text: glyphs are rasterised once per font and size into one alpha atlas,
//! then drawn as quads. The interface font draws what it has (Latin: advance
//! and kerning); anything else goes to a fallback font and is shaped there.
use crate::fallback::{Fallback, Shaped};
use crate::gl;
use crate::render::{Color, Renderer};
use fontdue::{Font, FontSettings};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

pub const REGULAR: u8 = 0;
pub const MEDIUM: u8 = 1;
pub const SEMIBOLD: u8 = 2;
pub const MONO: u8 = 3;
/// The og's headings: Geist at 700, drawn tighter (letter-spacing -0.025em).
pub const BOLD: u8 = 4;
/// The og's mono lines (facts, eyebrows): the mono face opened up (letter-spacing 0.14em), upper case.
pub const MONO_WIDE: u8 = 5;

/// The og's title-page kicker: SemiBold opened up (letter-spacing 0.22em), upper case.
pub const KICKER: u8 = 6;

/// The og's group labels (Settings' "YOU", "WATCH"): SemiBold opened up a little (0.08em), upper case.
pub const LABEL: u8 = 7;

/// Each style's face (index into the loaded fonts) and its letter-spacing in em. The interface's own
/// letter-spacing is the og's body (-0.011em); mono is set as it comes.
const FACE: [usize; 8] = [0, 1, 2, 3, 4, 3, 2, 2];
const TRACK: [f32; 8] = [-0.011, -0.011, -0.011, 0.0, -0.03, 0.14, 0.22, 0.08];

const ATLAS_W: usize = 1024;
const ATLAS_H: usize = 2048;
/// Remembered layouts are dropped past this many.
const MAX_CACHED: usize = 4000;

#[derive(Clone, Copy)]
struct Glyph {
    uv: [f32; 4],
    w: f32,
    h: f32,
    dx: f32,
    /// From the baseline up to the bitmap's top edge.
    top: f32,
    adv: f32,
}

/// A stretch of a line: in the interface font (None) or in a fallback font.
type Piece = (Option<usize>, Range<usize>);

pub struct Text {
    fonts: Vec<Font>,
    fallback: Fallback,
    glyphs: HashMap<(u8, u16, char), Glyph>,
    /// Fallback glyphs: (font, size, glyph number).
    other: HashMap<(u16, u16, u16), Glyph>,
    pieces: HashMap<u64, Rc<Vec<Piece>>>,
    shaped: HashMap<u64, Rc<Shaped>>,
    /// Lines already broken (`wrap`) and cut (`ellipsis`): both run for the same words every frame a screen is
    /// drawn (every poster's caption, every stream row), and each measures the words over and over.
    laid: HashMap<u64, Vec<String>>,
    /// Glyphs rasterised since the program started (development: what a slow frame spent its time on).
    pub made: u32,
    pixels: Vec<u8>,
    tex: u32,
    pen: (usize, usize),
    shelf: usize,
    /// Rows of the atlas changed since the last upload.
    dirty: Option<(usize, usize)>,
}

fn key(parts: (u32, u32, &str)) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

/// A layout's key: what is laid out, in which font and size, how wide, and how (`how` tells wrap and cut apart).
fn layout_key(font: u8, px: u16, s: &str, max_w: f32, how: u32) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (font, px, s, max_w.to_bits(), how).hash(&mut h);
    h.finish()
}

/// Characters that belong to whatever they follow: joiners and combining marks.
fn clings(ch: char) -> bool {
    matches!(ch as u32, 0x200C | 0x200D | 0x0300..=0x036F | 0xFE00..=0xFE0F)
}

/// Characters every writing uses: they stay inside a fallback run that goes on after them.
fn neutral(ch: char) -> bool {
    ch == ' ' || ch.is_ascii_punctuation() || ch.is_ascii_digit()
}

impl Text {
    pub fn new(r: &mut Renderer) -> Text {
        let load = |b: &[u8]| Font::from_bytes(b, FontSettings::default()).expect("bundled font");
        let fonts = vec![
            load(include_bytes!("../assets/Geist-Regular.ttf")),
            load(include_bytes!("../assets/Geist-Medium.ttf")),
            load(include_bytes!("../assets/Geist-SemiBold.ttf")),
            load(include_bytes!("../assets/GeistMono-Medium.ttf")),
            load(include_bytes!("../assets/Geist-Bold.ttf")),
        ];
        let pixels = vec![0u8; ATLAS_W * ATLAS_H];
        let tex = r.texture(ATLAS_W as i32, ATLAS_H as i32, gl::ALPHA, Some(&pixels));
        Text { fonts, fallback: Fallback::new(), glyphs: HashMap::new(), other: HashMap::new(), pieces: HashMap::new(), shaped: HashMap::new(), laid: HashMap::new(), made: 0, pixels, tex, pen: (1, 1), shelf: 0, dirty: None }
    }

    /// Puts a glyph's picture in the atlas and says where. A full atlas starts over:
    /// everything is forgotten and drawn again as it is next needed.
    fn place(&mut self, w: usize, h: usize, bitmap: &[u8]) -> [f32; 4] {
        if w == 0 || h == 0 {
            return [0.0; 4];
        }
        if self.pen.0 + w + 1 > ATLAS_W {
            self.pen = (1, self.pen.1 + self.shelf + 1);
            self.shelf = 0;
        }
        if self.pen.1 + h + 1 > ATLAS_H {
            self.glyphs.clear();
            self.other.clear();
            self.pixels.fill(0);
            (self.pen, self.shelf, self.dirty) = ((1, 1), 0, Some((0, ATLAS_H)));
        }
        let (x0, y0) = self.pen;
        for row in 0..h {
            self.pixels[(y0 + row) * ATLAS_W + x0..(y0 + row) * ATLAS_W + x0 + w].copy_from_slice(&bitmap[row * w..(row + 1) * w]);
        }
        self.pen.0 += w + 1;
        self.shelf = self.shelf.max(h);
        self.dirty = Some(match self.dirty {
            Some((a, b)) => (a.min(y0), b.max(y0 + h)),
            None => (y0, y0 + h),
        });
        [x0 as f32 / ATLAS_W as f32, y0 as f32 / ATLAS_H as f32, (x0 + w) as f32 / ATLAS_W as f32, (y0 + h) as f32 / ATLAS_H as f32]
    }

    fn glyph(&mut self, font: u8, px: u16, ch: char) -> Glyph {
        if let Some(g) = self.glyphs.get(&(font, px, ch)) {
            return *g;
        }
        let f = &self.fonts[FACE[font as usize]];
        // A character no font has (a rare symbol) becomes a space, not a box.
        let ch_real = if f.lookup_glyph_index(ch) == 0 && !ch.is_whitespace() { ' ' } else { ch };
        let (m, bitmap) = f.rasterize(ch_real, px as f32);
        self.made += 1;
        let uv = self.place(m.width, m.height, &bitmap);
        let g = Glyph { uv, w: m.width as f32, h: m.height as f32, dx: m.xmin as f32, top: (m.ymin + m.height as i32) as f32, adv: m.advance_width + TRACK[font as usize] * px as f32 };
        self.glyphs.insert((font, px, ch), g);
        g
    }

    fn other_glyph(&mut self, font: usize, px: u16, gid: u16) -> Glyph {
        if let Some(g) = self.other.get(&(font as u16, px, gid)) {
            return *g;
        }
        let g = match self.fallback.raster(font, gid, px as f32) {
            Some(b) => Glyph { uv: self.place(b.w, b.h, &b.data), w: b.w as f32, h: b.h as f32, dx: b.left, top: b.top, adv: 0.0 },
            None => Glyph { uv: [0.0; 4], w: 0.0, h: 0.0, dx: 0.0, top: 0.0, adv: 0.0 },
        };
        self.other.insert((font as u16, px, gid), g);
        g
    }

    /// Splits a line into stretches the interface font draws and stretches a fallback font shapes.
    fn pieces(&mut self, font: u8, s: &str) -> Rc<Vec<Piece>> {
        let k = key((font as u32, 0, s));
        if let Some(p) = self.pieces.get(&k) {
            return p.clone();
        }
        let chars: Vec<(usize, char)> = s.char_indices().collect();
        let mut out: Vec<Piece> = Vec::new();
        let (mut start, mut cur): (usize, Option<usize>) = (0, None);
        for (i, &(at, ch)) in chars.iter().enumerate() {
            let own = ch.is_whitespace() || self.fonts[FACE[font as usize]].lookup_glyph_index(ch) != 0;
            let kind = if clings(ch) {
                cur
            } else if own {
                // Spaces, digits and marks stay in a fallback run that goes on after them: the run is then shaped whole (a right-to-left sentence keeps its order).
                let goes_on = |me: &mut Text, f: usize| chars[i + 1..].iter().map(|c| c.1).find(|c| !neutral(*c)).is_some_and(|c| me.fonts[FACE[font as usize]].lookup_glyph_index(c) == 0 && me.fallback.font_for(c) == Some(f));
                match cur {
                    Some(f) if neutral(ch) && self.fallback.has(f, ch) && goes_on(self, f) => Some(f),
                    _ => None,
                }
            } else {
                self.fallback.font_for(ch).filter(|f| self.fallback.has(*f, ch))
            };
            if kind != cur {
                if at > start {
                    out.push((cur, start..at));
                }
                (start, cur) = (at, kind);
            }
        }
        if s.len() > start {
            out.push((cur, start..s.len()));
        }
        if self.pieces.len() > MAX_CACHED {
            self.pieces.clear();
        }
        let out = Rc::new(out);
        self.pieces.insert(k, out.clone());
        out
    }

    fn shape(&mut self, font: usize, px: u16, s: &str) -> Rc<Shaped> {
        let k = key((font as u32 + 1000, px as u32, s));
        if let Some(found) = self.shaped.get(&k) {
            return found.clone();
        }
        if self.shaped.len() > MAX_CACHED {
            self.shaped.clear();
        }
        let done = Rc::new(self.fallback.shape(font, s, px as f32));
        self.shaped.insert(k, done.clone());
        done
    }

    /// Sends newly rasterised glyphs to the GPU. Call once a frame, before drawing.
    pub fn sync(&mut self, r: &mut Renderer) {
        if let Some((a, b)) = self.dirty.take() {
            r.upload_rows(self.tex, ATLAS_W as i32, a as i32, (b - a) as i32, gl::ALPHA, &self.pixels[a * ATLAS_W..b * ATLAS_W]);
        }
    }

    /// Glyphs were rasterised that the GPU has not seen yet: draw one more frame.
    pub fn pending(&self) -> bool {
        self.dirty.is_some()
    }

    fn plain_width(&mut self, font: u8, px: u16, s: &str) -> f32 {
        let mut x = 0.0;
        let mut prev: Option<char> = None;
        for ch in s.chars() {
            if let Some(p) = prev {
                x += self.fonts[FACE[font as usize]].horizontal_kern(p, ch, px as f32).unwrap_or(0.0);
            }
            x += self.glyph(font, px, ch).adv;
            prev = Some(ch);
        }
        x
    }

    pub fn width(&mut self, font: u8, px: u16, s: &str) -> f32 {
        if s.is_ascii() {
            return self.plain_width(font, px, s);
        }
        let pieces = self.pieces(font, s);
        pieces.iter().map(|(other, range)| match other {
            None => self.plain_width(font, px, &s[range.clone()]),
            Some(f) => self.shape(*f, px, &s[range.clone()]).width,
        }).sum()
    }

    fn plain_draw(&mut self, r: &mut Renderer, font: u8, px: u16, x: f32, y: f32, s: &str, c: Color) -> f32 {
        let mut pen = x;
        let mut prev: Option<char> = None;
        for ch in s.chars() {
            if let Some(p) = prev {
                pen += self.fonts[FACE[font as usize]].horizontal_kern(p, ch, px as f32).unwrap_or(0.0);
            }
            let g = self.glyph(font, px, ch);
            if g.w > 0.0 {
                r.glyph(self.tex, (pen + g.dx).round(), (y - g.top).round(), g.w, g.h, g.uv, c);
            }
            pen += g.adv;
            prev = Some(ch);
        }
        pen - x
    }

    /// Draws one line with its baseline at `y`. Returns the width drawn.
    pub fn draw(&mut self, r: &mut Renderer, font: u8, px: u16, x: f32, y: f32, s: &str, c: Color) -> f32 {
        if c[3] == 0 {
            return 0.0;
        }
        if s.is_ascii() {
            return self.plain_draw(r, font, px, x, y, s, c);
        }
        let pieces = self.pieces(font, s);
        let mut pen = x;
        for (other, range) in pieces.iter() {
            let part = &s[range.clone()];
            match other {
                None => pen += self.plain_draw(r, font, px, pen, y, part, c),
                Some(f) => {
                    let shaped = self.shape(*f, px, part);
                    for placed in &shaped.glyphs {
                        let g = self.other_glyph(*f, px, placed.gid);
                        if g.w > 0.0 {
                            r.glyph(self.tex, (pen + placed.x + g.dx).round(), (y - placed.y - g.top).round(), g.w, g.h, g.uv, c);
                        }
                    }
                    pen += shaped.width;
                }
            }
        }
        pen - x
    }

    fn remember(&mut self, k: u64, lines: &[String]) {
        if self.laid.len() > MAX_CACHED {
            self.laid.clear();
        }
        self.laid.insert(k, lines.to_vec());
    }

    /// Breaks `s` into at most `max_lines` lines no wider than `max_w`; the last one ends in an ellipsis when text is left over.
    pub fn wrap(&mut self, font: u8, px: u16, s: &str, max_w: f32, max_lines: usize) -> Vec<String> {
        let k = layout_key(font, px, s, max_w, max_lines as u32);
        if let Some(lines) = self.laid.get(&k) {
            return lines.clone();
        }
        let lines = self.wrap_now(font, px, s, max_w, max_lines);
        self.remember(k, &lines);
        lines
    }

    fn wrap_now(&mut self, font: u8, px: u16, s: &str, max_w: f32, max_lines: usize) -> Vec<String> {
        // Writing without spaces (Chinese, Japanese, Thai) breaks between characters.
        let mut words: Vec<String> = Vec::new();
        for word in s.split_whitespace() {
            if word.is_ascii() || self.width(font, px, word) <= max_w {
                words.push(word.to_string());
                continue;
            }
            let mut part = String::new();
            for ch in word.chars() {
                part.push(ch);
                if !clings(ch) && self.width(font, px, &part) > max_w * 0.9 {
                    words.push(std::mem::take(&mut part));
                }
            }
            words.extend(Some(part).filter(|p| !p.is_empty()));
        }
        let mut lines: Vec<String> = Vec::new();
        let mut cur = String::new();
        for word in words {
            let trial = if cur.is_empty() { word.clone() } else { format!("{cur} {word}") };
            if cur.is_empty() || self.width(font, px, &trial) <= max_w {
                cur = trial;
                continue;
            }
            if lines.len() + 1 >= max_lines {
                // No room for another line: this one takes the mark.
                lines.push(self.ellipsis(font, px, &cur, max_w, true));
                return lines;
            }
            lines.push(std::mem::replace(&mut cur, word));
        }
        if !cur.is_empty() {
            lines.push(self.ellipsis(font, px, &cur, max_w, false));
        }
        lines
    }

    /// `s` cut to `max_w` with a trailing ellipsis (always, when `force`).
    pub fn ellipsis(&mut self, font: u8, px: u16, s: &str, max_w: f32, force: bool) -> String {
        let k = layout_key(font, px, s, max_w, if force { u32::MAX } else { u32::MAX - 1 });
        if let Some(cut) = self.laid.get(&k).and_then(|l| l.first()) {
            return cut.clone();
        }
        let cut = self.cut(font, px, s, max_w, force);
        self.remember(k, std::slice::from_ref(&cut));
        cut
    }

    fn cut(&mut self, font: u8, px: u16, s: &str, max_w: f32, force: bool) -> String {
        if !force && self.width(font, px, s) <= max_w {
            return s.to_string();
        }
        // The longest start of `s` that fits with the mark, found by halving (it took one character off at a time,
        // measuring the whole line again each time: a long release name cost thousands of glyph look-ups a row).
        let ends: Vec<usize> = s.char_indices().map(|(i, _)| i).skip(1).chain(std::iter::once(s.len())).collect();
        let line = |n: usize| format!("{}…", if n == 0 { "" } else { s[..ends[n - 1]].trim_end() });
        let n = longest(ends.len(), |n| self.width(font, px, &line(n)) <= max_w);
        line(n)
    }
}

/// The largest `n` in 0..=`most` for which `fits(n)` holds, `fits` holding for every smaller `n` too (0 is taken
/// to fit: a lone mark is the shortest there is).
fn longest(most: usize, mut fits: impl FnMut(usize) -> bool) -> usize {
    let (mut lo, mut hi) = (0, most);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

#[cfg(test)]
mod tests {
    use super::longest;

    #[test]
    fn the_longest_start_that_fits_is_found_by_halving() {
        for most in 0..40 {
            for room in 0..45 {
                let mut asked = 0;
                let got = longest(most, |n| {
                    asked += 1;
                    n <= room
                });
                assert_eq!(got, most.min(room), "most {most}, room {room}");
                assert!(asked <= 7, "{asked} measures for {most} characters");
            }
        }
    }
}
