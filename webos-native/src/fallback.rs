//! Fonts for the writing the interface font does not have (Malayalam, Arabic,
//! Hindi, Chinese…): found among the fonts shipped beside the program and the
//! system's own, read only when a title or a subtitle first needs them, and
//! shaped properly (joined letters, vowel signs, right-to-left).
use ab_glyph::{Font as _, FontRef, GlyphId, PxScale};
use rustybuzz::{Face, UnicodeBuffer};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct Placed {
    pub gid: u16,
    /// Where the glyph goes from the run's start, and how far above the baseline.
    pub x: f32,
    pub y: f32,
}

pub struct Shaped {
    pub glyphs: Vec<Placed>,
    pub width: f32,
}

pub struct Bitmap {
    pub w: usize,
    pub h: usize,
    pub left: f32,
    /// From the baseline up to the bitmap's top edge.
    pub top: f32,
    pub data: Vec<u8>,
}

struct Loaded {
    face: Face<'static>,
    outline: FontRef<'static>,
    upem: f32,
}

enum Slot {
    Unread(PathBuf),
    Ready(Box<Loaded>),
    Bad,
}

pub struct Fallback {
    /// Every candidate: its file name in lower case, and the font once read.
    slots: Vec<(String, Slot)>,
    /// The font found for each block of 128 characters (None: nobody has it).
    by_block: HashMap<u32, Option<usize>>,
}

/// Words in a font file's name that say it is not the plain upright cut.
const NOT_REGULAR: [&str; 12] = ["bold", "italic", "oblique", "thin", "light", "black", "condensed", "medium", "extra", "semi", "mono", "serif"];
/// How many fonts are opened at most to find one for a character.
const MAX_TRIES: usize = 60;

/// Words to look for in a font's file name first, by what `ch` is.
fn hints(ch: char) -> &'static [&'static str] {
    match ch as u32 {
        0x0590..=0x05FF => &["hebrew"],
        0x0600..=0x06FF | 0x0750..=0x077F | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => &["arabic"],
        0x0900..=0x097F => &["devanagari"],
        0x0980..=0x09FF => &["bengali"],
        0x0A00..=0x0A7F => &["gurmukhi"],
        0x0A80..=0x0AFF => &["gujarati"],
        0x0B80..=0x0BFF => &["tamil"],
        0x0C00..=0x0C7F => &["telugu"],
        0x0C80..=0x0CFF => &["kannada"],
        0x0D00..=0x0D7F => &["malayalam"],
        0x0D80..=0x0DFF => &["sinhala"],
        0x0E00..=0x0E7F => &["thai"],
        // emoji (watch-party reactions): the black-and-white Noto Emoji shipped beside the program
        0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF => &["emoji"],
        0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF => &["cjk", "fallback", "gothic", "hei", "ming", "song"],
        _ => &["notosans-regular", "dejavusans.", "roboto-regular", "liberationsans-regular"],
    }
}

fn scan(dir: &Path, depth: u32, out: &mut Vec<(String, Slot)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            if depth > 0 {
                scan(&path, depth - 1, out);
            }
            continue;
        }
        let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        let font = name.ends_with(".ttf") || name.ends_with(".otf") || name.ends_with(".ttc");
        if font && !NOT_REGULAR.iter().any(|w| name.contains(w)) && !out.iter().any(|(n, _)| *n == name) {
            out.push((name, Slot::Unread(path)));
        }
    }
}

impl Fallback {
    /// Lists the candidates: the fonts shipped with the program, then the system's. Nothing is read yet.
    pub fn new() -> Fallback {
        let mut slots = Vec::new();
        if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
            // Beside the program on a television; in the project while developing.
            for own in [dir.join("fonts"), dir.join("../../assets/fonts"), dir.join("../../../assets/fonts")] {
                scan(&own, 0, &mut slots);
            }
        }
        scan(Path::new("/usr/share/fonts"), 4, &mut slots);
        Fallback { slots, by_block: HashMap::new() }
    }

    fn loaded(&mut self, ix: usize) -> Option<&Loaded> {
        let slot = &mut self.slots.get_mut(ix)?.1;
        if let Slot::Unread(path) = slot {
            let began = std::time::Instant::now();
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            // A font stays for the life of the program: its bytes are never given back.
            *slot = match std::fs::read(&*path).ok().map(|bytes| &*Box::leak(bytes.into_boxed_slice())) {
                Some(data) => match (Face::from_slice(data, 0), FontRef::try_from_slice_and_index(data, 0)) {
                    (Some(face), Ok(outline)) => {
                        let upem = face.units_per_em() as f32;
                        Slot::Ready(Box::new(Loaded { face, outline, upem }))
                    }
                    _ => Slot::Bad,
                },
                None => Slot::Bad,
            };
            crate::log(&format!("text: font {name} read in {} ms", began.elapsed().as_millis()));
        }
        match slot {
            Slot::Ready(font) => Some(font),
            _ => None,
        }
    }

    pub fn has(&mut self, font: usize, ch: char) -> bool {
        self.loaded(font).is_some_and(|f| f.face.glyph_index(ch).is_some())
    }

    /// A font that can draw `ch`: one whose name says it is for that writing first, then any.
    pub fn font_for(&mut self, ch: char) -> Option<usize> {
        let block = ch as u32 >> 7;
        if let Some(found) = self.by_block.get(&block) {
            return *found;
        }
        let words = hints(ch);
        let named = |name: &str| words.iter().any(|w| name.contains(w));
        let mut order: Vec<usize> = (0..self.slots.len()).filter(|i| named(&self.slots[*i].0)).collect();
        order.extend((0..self.slots.len()).filter(|i| !named(&self.slots[*i].0)));
        let found = order.into_iter().take(MAX_TRIES).find(|i| self.has(*i, ch));
        self.by_block.insert(block, found);
        found
    }

    /// Lays `text` out in one font at `px`: which glyphs, where. The writing's own direction is followed.
    pub fn shape(&mut self, font: usize, text: &str, px: f32) -> Shaped {
        let Some(f) = self.loaded(font) else { return Shaped { glyphs: Vec::new(), width: 0.0 } };
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let out = rustybuzz::shape(&f.face, &[], buffer);
        let k = px / f.upem;
        let mut pen = 0.0;
        let mut glyphs = Vec::with_capacity(out.len());
        for (info, pos) in out.glyph_infos().iter().zip(out.glyph_positions()) {
            glyphs.push(Placed { gid: info.glyph_id as u16, x: pen + pos.x_offset as f32 * k, y: pos.y_offset as f32 * k });
            pen += pos.x_advance as f32 * k;
        }
        Shaped { glyphs, width: pen }
    }

    /// One glyph's picture at `px`. None for a glyph with nothing to draw (a space).
    pub fn raster(&mut self, font: usize, gid: u16, px: f32) -> Option<Bitmap> {
        let f = self.loaded(font)?;
        let scale = PxScale::from(px * f.outline.height_unscaled() / f.upem);
        let outline = f.outline.outline_glyph(GlyphId(gid).with_scale(scale))?;
        let b = outline.px_bounds();
        let (w, h) = (b.width().ceil() as usize, b.height().ceil() as usize);
        if w == 0 || h == 0 || w > 400 || h > 400 {
            return None;
        }
        let mut data = vec![0u8; w * h];
        outline.draw(|x, y, cover| {
            if let Some(p) = data.get_mut(y as usize * w + x as usize) {
                *p = (cover.clamp(0.0, 1.0) * 255.0) as u8;
            }
        });
        Some(Bitmap { w, h, left: b.min.x, top: -b.min.y, data })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fonts_are_sought_by_the_writing_they_are_for() {
        assert_eq!(hints('മ'), ["malayalam"]);
        assert_eq!(hints('ع'), ["arabic"]);
        assert!(hints('日').contains(&"cjk"));
        assert!(hints('я').contains(&"notosans-regular"));
    }

    #[test]
    fn malayalam_is_shaped_not_spelled_out() {
        let mut fb = Fallback::new();
        // The fonts ship with the project; a machine without them has nothing to check.
        let Some(font) = fb.font_for('മ') else { return };
        // "ക്ക" is three characters and one joined letter in a font that knows the script.
        let joined = fb.shape(font, "ക്ക", 40.0);
        let apart = fb.shape(font, "ക", 40.0);
        assert!(joined.glyphs.len() < 3, "{} glyphs", joined.glyphs.len());
        assert!(joined.width > 0.0 && apart.width > 0.0);
        assert!(fb.raster(font, apart.glyphs[0].gid, 40.0).is_some_and(|b| b.w > 8 && b.data.iter().any(|p| *p > 200)));
    }

    #[test]
    fn every_reaction_has_a_picture() {
        assert_eq!(hints('😂'), ["emoji"]);
        let mut fb = Fallback::new();
        let Some(font) = fb.font_for('😂') else { return };
        assert!(fb.slots[font].0.contains("emoji"));
        // the party's stock five and the picker's (crate::party) all draw, not as empty boxes
        for e in crate::party::REACT_MORE.iter().chain(crate::party::REACTIONS.iter()) {
            let ch = e.chars().next().unwrap();
            assert!(fb.has(font, ch), "{e} has no glyph");
            let run = fb.shape(font, e, 40.0);
            assert!(fb.raster(font, run.glyphs[0].gid, 40.0).is_some_and(|b| b.w > 8 && b.data.iter().any(|p| *p > 200)), "{e} draws nothing");
        }
    }

    #[test]
    fn arabic_runs_right_to_left() {
        let mut fb = Fallback::new();
        let Some(font) = fb.font_for('ع') else { return };
        // Two letters come back in the order they are drawn: the last one first.
        let both = fb.shape(font, "عب", 40.0);
        let first = fb.shape(font, "ع", 40.0);
        assert_eq!(both.glyphs.len(), 2);
        assert_ne!(both.glyphs[0].gid, first.glyphs[0].gid);
    }
}
