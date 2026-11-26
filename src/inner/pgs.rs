//! Picture subtitles (a Blu-ray's, `S_HDMV/PGS`), drawn by the app as the web
//! player draws them: each display set's segments read, its pictures decoded
//! from their runs, coloured from its palette, and put together into what is
//! on the screen from that moment.
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug)]
pub struct Obj {
    pub id: u16,
    pub x: u16,
    pub y: u16,
    /// A part of the picture to show: x, y, width, height.
    pub crop: Option<[u16; 4]>,
}

#[derive(Clone, Debug)]
pub struct Pcs {
    pub w: u16,
    pub h: u16,
    /// Non-zero: this set draws the screen afresh.
    pub state: u8,
    pub pal: u8,
    pub objs: Vec<Obj>,
}

#[derive(Clone, Debug, Default)]
pub struct Set {
    pub pcs: Option<Pcs>,
    /// Palettes by id: entries of [index, Y, Cr, Cb, alpha].
    pub pals: HashMap<u8, Vec<u8>>,
    /// Pictures by id: width, height, run-length data.
    pub ods: HashMap<u16, (u16, u16, Vec<u8>)>,
}

fn u16at(b: &[u8], at: usize) -> u16 {
    (b[at] as u16) << 8 | b[at + 1] as u16
}

/// A display set's segments; None when the bytes are not segments from end to end.
pub fn set(b: &[u8]) -> Option<Set> {
    let mut out = Set::default();
    let mut p = 0;
    while p + 3 <= b.len() {
        let (kind, s) = (b[p], p + 3);
        let e = s + u16at(b, p + 1) as usize;
        if e > b.len() {
            return None;
        }
        let len = e - s;
        match kind {
            0x16 => {
                if len < 11 {
                    return None;
                }
                let mut pcs = Pcs { w: u16at(b, s), h: u16at(b, s + 2), state: b[s + 7] & 0xC0, pal: b[s + 9], objs: Vec::new() };
                let (mut q, mut n) = (s + 11, b[s + 10]);
                while n > 0 && q + 8 <= e {
                    let cut = b[q + 3] & 0x80 != 0;
                    let mut o = Obj { id: u16at(b, q), x: u16at(b, q + 4), y: u16at(b, q + 6), crop: None };
                    q += 8;
                    if cut {
                        if q + 8 > e {
                            break;
                        }
                        o.crop = Some([u16at(b, q), u16at(b, q + 2), u16at(b, q + 4), u16at(b, q + 6)]);
                        q += 8;
                    }
                    pcs.objs.push(o);
                    n -= 1;
                }
                out.pcs = Some(pcs);
            }
            0x14 if len >= 2 => {
                out.pals.insert(b[s], b[s + 2..e].to_vec());
            }
            0x15 => {
                if len < 4 {
                    return None;
                }
                let id = u16at(b, s);
                if b[s + 3] & 0x80 != 0 {
                    if len < 11 {
                        return None;
                    }
                    out.ods.insert(id, (u16at(b, s + 7), u16at(b, s + 9), b[s + 11..e].to_vec()));
                } else if let Some(o) = out.ods.get_mut(&id) {
                    o.2.extend_from_slice(&b[s + 4..e]);
                }
            }
            0x14 | 0x17 | 0x80 => {}
            _ => return None,
        }
        p = e;
    }
    (p == b.len() && p > 0).then_some(out)
}

/// A picture's runs, one palette index per pixel, row by row.
pub fn pixels(w: usize, h: usize, data: &[u8]) -> Vec<u8> {
    let mut px = vec![0u8; w * h];
    let (mut x, mut y, mut it) = (0usize, 0usize, data.iter().copied());
    while y < h {
        let Some(mut c) = it.next() else { break };
        let mut run = 1usize;
        if c == 0 {
            let Some(f) = it.next() else { break };
            if f == 0 {
                (x, y) = (0, y + 1);
                continue;
            }
            run = (f & 0x3F) as usize;
            if f & 0x40 != 0 {
                let Some(lo) = it.next() else { break };
                run = run << 8 | lo as usize;
            }
            if f & 0x80 != 0 {
                let Some(v) = it.next() else { break };
                c = v;
            } else {
                c = 0;
            }
        }
        if c != 0 && x < w {
            let end = (x + run).min(w);
            px[y * w + x..y * w + end].fill(c);
        }
        x += run;
    }
    px
}

/// A palette as 256 colours (R, G, B, A). They are video colours: BT.709 for an HD picture, BT.601 below.
pub fn colours(entries: &[u8], hd: bool) -> [[u8; 4]; 256] {
    let (kr, kgb, kgr, kb) = if hd { (1.793, 0.213, 0.533, 2.112) } else { (1.596, 0.392, 0.813, 2.017) };
    let c8 = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    let mut pal = [[0u8; 4]; 256];
    for e in entries.chunks_exact(5) {
        let (y, cr, cb) = (1.164 * (e[1] as f64 - 16.0), e[2] as f64 - 128.0, e[3] as f64 - 128.0);
        pal[e[0] as usize] = [c8(y + kr * cr), c8(y - kgb * cb - kgr * cr), c8(y + kb * cb), e[4]];
    }
    pal
}

/// What is on the screen: the video plane's size, and one picture (the pictures' box) at its place in it.
pub struct Screen {
    pub w: u16,
    pub h: u16,
    pub x: u16,
    pub y: u16,
    pub pw: u32,
    pub ph: u32,
    pub rgba: Vec<u8>,
}

pub enum Shown {
    Nothing,
    /// A set it needs has not been read yet (its place in the list).
    Wait(usize),
    Show(Screen),
}

/// What point `i` shows. A set may only move or clear what an earlier one brought, so the sets back to the last that
/// draws the screen afresh are put together (sixteen at most). `sets` holds what was read (None: read, not a set).
pub fn compose(sets: &BTreeMap<usize, Option<Set>>, i: usize) -> Shown {
    let Some(here) = sets.get(&i) else { return Shown::Wait(i) };
    let _ = here;
    let mut from = i;
    while from > 0 && i - from < 16 && !sets.get(&from).and_then(|s| s.as_ref()).and_then(|s| s.pcs.as_ref()).is_some_and(|p| p.state != 0) {
        if !sets.contains_key(&(from - 1)) {
            return Shown::Wait(from - 1);
        }
        from -= 1;
    }
    let (mut pcs, mut ods, mut pals) = (None, HashMap::new(), HashMap::new());
    for s in (from..=i).filter_map(|j| sets.get(&j).and_then(|s| s.as_ref())) {
        if s.pcs.is_some() {
            pcs = s.pcs.clone();
        }
        ods.extend(s.ods.iter().map(|(k, v)| (*k, v)));
        pals.extend(s.pals.iter().map(|(k, v)| (*k, v)));
    }
    let Some(pcs) = pcs.filter(|p| !p.objs.is_empty() && p.w > 0 && p.h > 0) else { return Shown::Nothing };
    let Some(pal) = pals.get(&pcs.pal) else { return Shown::Nothing };
    let pal = colours(pal, pcs.h > 576);
    // Each picture with its crop, at its place.
    let parts: Vec<(i64, i64, usize, usize, Vec<u8>)> = pcs.objs.iter().filter_map(|o| {
        let (w, h, data) = ods.get(&o.id)?;
        let (w, h) = (*w as usize, *h as usize);
        let px = pixels(w, h, data);
        let [cx, cy, cw, ch] = o.crop.map_or([0, 0, w as u16, h as u16], |c| c);
        let (cx, cy) = ((cx as usize).min(w), (cy as usize).min(h));
        let (cw, ch) = ((cw as usize).min(w - cx), (ch as usize).min(h - cy));
        let mut rgba = Vec::with_capacity(cw * ch * 4);
        for row in cy..cy + ch {
            for col in cx..cx + cw {
                rgba.extend_from_slice(&pal[px[row * w + col] as usize]);
            }
        }
        Some((o.x as i64, o.y as i64, cw, ch, rgba))
    }).collect();
    if parts.is_empty() {
        return Shown::Nothing;
    }
    let (x0, y0) = (parts.iter().map(|p| p.0).min().unwrap_or(0), parts.iter().map(|p| p.1).min().unwrap_or(0));
    let (x1, y1) = (parts.iter().map(|p| p.0 + p.2 as i64).max().unwrap_or(0), parts.iter().map(|p| p.1 + p.3 as i64).max().unwrap_or(0));
    let (bw, bh) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let mut canvas = vec![0u8; bw * bh * 4];
    for (x, y, w, h, rgba) in &parts {
        for row in 0..*h {
            let at = ((*y - y0) as usize + row) * bw * 4 + (*x - x0) as usize * 4;
            canvas[at..at + w * 4].copy_from_slice(&rgba[row * w * 4..(row + 1) * w * 4]);
        }
    }
    Shown::Show(Screen { w: pcs.w, h: pcs.h, x: x0 as u16, y: y0 as u16, pw: bw as u32, ph: bh as u32, rgba: canvas })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(kind: u8, body: &[u8]) -> Vec<u8> {
        [&[kind, (body.len() >> 8) as u8, body.len() as u8][..], body].concat()
    }

    #[test]
    fn a_set_becomes_a_picture_at_its_place() {
        // 1920x1080, a fresh screen, palette 0, one object (id 1) at 100,900.
        let pcs = seg(0x16, &[7, 128, 4, 56, 0x10, 0, 1, 0x80, 0, 0, 1, 0, 1, 0, 0, 0, 100, 3, 132]);
        // Palette 0: index 1 is white and solid (Y 235, Cr 128, Cb 128).
        let pds = seg(0x14, &[0, 0, 1, 235, 128, 128, 255]);
        // A 4x2 picture: row 1 = 4 of colour 1; row 2 = 2 clear then 2 of colour 1.
        let runs = [0x00, 0x84, 1, 0, 0, 0x00, 0x02, 0x00, 0x82, 1, 0, 0];
        let ods = seg(0x15, &[[0, 1, 0, 0x80, 0, 0, 0, 0, 4, 0, 2].as_slice(), &runs].concat());
        let s = set(&[pcs, pds, ods, seg(0x80, &[])].concat()).unwrap();
        assert_eq!(pixels(4, 2, &s.ods[&1].2), [1, 1, 1, 1, 0, 0, 1, 1]);
        let sets = BTreeMap::from([(0usize, Some(s))]);
        let Shown::Show(sc) = compose(&sets, 0) else { panic!("nothing shown") };
        assert_eq!((sc.w, sc.h, sc.x, sc.y, sc.pw, sc.ph), (1920, 1080, 100, 900, 4, 2));
        assert_eq!(&sc.rgba[0..4], &[255, 255, 255, 255]);
        assert_eq!(&sc.rgba[16..20], &[0, 0, 0, 0]);
        // Bytes that are not segments to the end are not a set.
        assert!(set(&[0x16, 0, 50, 1]).is_none());
        // A later set that only clears (no fresh screen) needs the one before it read first.
        let clear = set(&seg(0x16, &[7, 128, 4, 56, 0x10, 0, 2, 0x00, 0, 0, 0])).unwrap();
        let mut two = BTreeMap::from([(1usize, Some(clear))]);
        assert!(matches!(compose(&two, 1), Shown::Wait(0)));
        two.insert(0, None);
        assert!(matches!(compose(&two, 1), Shown::Nothing));
    }
}
