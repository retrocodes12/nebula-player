//! The web player's own icons (its SVGs on a 24-unit grid), drawn the way a
//! browser draws them: strokes with round ends and joins and filled shapes,
//! smoothed at their edges, made once per size into a texture and tinted when
//! drawn. The player's and the toolbar's drawings come from here, so they look
//! like the original's and not like lines put together.
use crate::render::{Color, Renderer};
use std::cell::RefCell;
use std::collections::HashMap;

/// One part of an icon: a path (SVG path text), a circle (cx, cy, r) or a rectangle (x, y, w, h, corner radius);
/// filled, or drawn with the icon's stroke.
pub enum Part {
    Path(&'static str, bool),
    Circle(f32, f32, f32, bool),
    Rect(f32, f32, f32, f32, f32, bool),
}
use Part::{Circle, Path, Rect};

pub struct Icon {
    pub name: &'static str,
    pub stroke: f32,
    pub parts: &'static [Part],
}

pub const BACK: Icon = Icon { name: "back", stroke: 2.1, parts: &[Path("M15 5l-7 7 7 7", false)] };
pub const INFO: Icon = Icon { name: "info", stroke: 2.0, parts: &[Circle(12.0, 12.0, 9.0, false), Path("M12 11v5M12 8h.01", false)] };
pub const REWIND: Icon = Icon { name: "rew", stroke: 2.0, parts: &[Path("M11 17a5 5 0 1 0 0-10H5", false), Path("m8 4-3 3 3 3", false)] };
pub const FORWARD: Icon = Icon { name: "fwd", stroke: 2.0, parts: &[Path("M13 17A5 5 0 1 1 13 7h6", false), Path("m16 4 3 3-3 3", false)] };
pub const PLAY: Icon = Icon { name: "play", stroke: 0.0, parts: &[Path("M8 5v14l11-7z", true)] };
pub const PAUSE: Icon = Icon { name: "pause", stroke: 0.0, parts: &[Path("M7 5h4v14H7zM13 5h4v14h-4z", true)] };
pub const NEXT: Icon = Icon { name: "next", stroke: 1.9, parts: &[Path("M6 5.5v13l9.5-6.5z", true), Path("M18.5 5.5v13", false)] };
pub const SUBTITLES: Icon = Icon { name: "subs", stroke: 1.9, parts: &[Rect(3.0, 5.0, 18.0, 14.0, 3.0, false), Path("M7 14.5h4M13.5 14.5H17M7 10.5h10", false)] };
pub const AUDIO: Icon = Icon { name: "audio", stroke: 1.9, parts: &[Path("M4 9.5v5h3.2L12 18.5v-13L7.2 9.5z", false), Path("M15.5 8.8a4.5 4.5 0 0 1 0 6.4M18.3 6a8.3 8.3 0 0 1 0 12", false)] };
pub const QUALITY: Icon = Icon {
    name: "quality",
    stroke: 1.9,
    parts: &[Path("M4 7h8.5M16.5 7H20M4 12h2.5M10.5 12H20M4 17h10.5M18.5 17H20", false), Circle(14.5, 7.0, 2.0, false), Circle(8.5, 12.0, 2.0, false), Circle(16.5, 17.0, 2.0, false)],
};
pub const SPEED: Icon = Icon { name: "speed", stroke: 1.9, parts: &[Path("M5.2 18.2a9 9 0 1 1 13.6 0", false), Path("M12 13.5l4.2-4.7", false), Circle(12.0, 13.5, 1.4, true)] };
pub const SLEEP: Icon = Icon { name: "sleep", stroke: 1.9, parts: &[Path("M19.5 14.2A8 8 0 0 1 9.8 4.5a8 8 0 1 0 9.7 9.7z", false)] };
pub const PARTY: Icon = Icon { name: "party", stroke: 1.9, parts: &[Circle(9.0, 8.0, 3.2, false), Path("M3.2 19a5.8 5.8 0 0 1 11.6 0", false), Path("M15.5 5.3a3.2 3.2 0 0 1 0 5.4M16.8 13.6a5.8 5.8 0 0 1 4 5.4", false)] };
pub const PICTURE: Icon = Icon { name: "picture", stroke: 2.0, parts: &[Path("M8 4H4v4M16 4h4v4M8 20H4v-4M16 20h4v-4", false)] };
pub const CHAPTERS: Icon = Icon { name: "chapters", stroke: 1.9, parts: &[Path("M4 6h16M4 12h10M4 18h13", false)] };
/// Ask the add-ons again (the og's `chip-ico` arrow).
pub const REFRESH: Icon = Icon { name: "refresh", stroke: 2.0, parts: &[Path("M20 12a8 8 0 1 1-2.34-5.66", false), Path("M20 4v5h-5", false)] };
/// A link that opens outside (`.slink svg`).
pub const OPEN: Icon = Icon { name: "open", stroke: 2.0, parts: &[Path("M14 4h6v6", false), Path("M20 4l-9 9", false), Path("M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5", false)] };
/// Settings' menu (the og's `.con-item` icons).
pub const PROFILE: Icon = Icon { name: "s-profile", stroke: 2.0, parts: &[Circle(12.0, 8.0, 4.0, false), Path("M4 21c0-4 3.6-7 8-7s8 3 8 7", false)] };
pub const PARTY_SET: Icon = Icon { name: "s-party", stroke: 2.0, parts: &[Circle(9.0, 8.0, 3.2, false), Path("M2.5 20c0-3.3 2.9-6 6.5-6s6.5 2.7 6.5 6", false), Path("M16 4.6a3.2 3.2 0 0 1 0 6.4M17.5 14.4c2.4.6 4 2.5 4 5.6", false)] };
pub const PLAYBACK: Icon = Icon { name: "s-playback", stroke: 2.0, parts: &[Circle(12.0, 12.0, 9.0, false), Path("M10 8.5v7l6-3.5-6-3.5Z", false)] };
pub const STREAMS_SET: Icon = Icon { name: "s-streams", stroke: 2.0, parts: &[Path("M4 7h16M4 12h16M4 17h10", false), Circle(18.5, 17.0, 2.0, false)] };
pub const ABOUT: Icon = Icon { name: "s-about", stroke: 2.0, parts: &[Circle(12.0, 12.0, 9.0, false), Path("M12 11v5M12 8h.01", false)] };
pub const DEVICE: Icon = Icon { name: "s-device", stroke: 2.0, parts: &[Rect(3.0, 4.0, 18.0, 12.0, 2.0, false), Path("M8 20h8M12 16v4", false)] };
pub const SYNCED: Icon = Icon { name: "s-synced", stroke: 2.0, parts: &[Path("M20 11a8 8 0 0 0-14.3-4.3L4 9", false), Path("M4 4v5h5", false), Path("M4 13a8 8 0 0 0 14.3 4.3L20 15", false), Path("M20 20v-5h-5", false)] };
pub const CHEVRON: Icon = Icon { name: "chev", stroke: 2.0, parts: &[Path("M9 5l7 7-7 7", false)] };
/// The add-on rows' handle, Configure's gear and remove's cross (the og's `.addon-grip`, `.addon-cfg`, `.addon-del`).
pub const GRIP: Icon = Icon { name: "grip", stroke: 0.0, parts: &[Circle(9.0, 6.0, 1.6, true), Circle(15.0, 6.0, 1.6, true), Circle(9.0, 12.0, 1.6, true), Circle(15.0, 12.0, 1.6, true), Circle(9.0, 18.0, 1.6, true), Circle(15.0, 18.0, 1.6, true)] };
pub const GEAR: Icon = Icon { name: "gear", stroke: 2.0, parts: &[Path("M4 7h10M18 7h2M4 17h4M12 17h8", false), Circle(16.0, 7.0, 2.0, false), Circle(10.0, 17.0, 2.0, false)] };
pub const CLOSE: Icon = Icon { name: "close", stroke: 2.4, parts: &[Path("M6 6l12 12M18 6L6 18", false)] };
/// A rating star (`.det-rate .star`).
pub const STAR: Icon = Icon { name: "star", stroke: 0.0, parts: &[Path("M12 2.6l2.94 5.96 6.58.96-4.76 4.64 1.12 6.55L12 17.62l-5.88 3.09 1.12-6.55L2.48 9.52l6.58-.96z", true)] };
/// A profile's lock (`.who-lk`).
pub const LOCK: Icon = Icon {
    name: "lock",
    stroke: 0.0,
    parts: &[Path("M17 9h-1V7a4 4 0 0 0-8 0v2H7a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-9a2 2 0 0 0-2-2zm-7-2a2 2 0 0 1 4 0v2h-4V7zm2 10.5a1.5 1.5 0 1 1 0-3 1.5 1.5 0 0 1 0 3z", true)],
};
/// The rail's icons (the og's `#rail` SVGs).
pub const HOME: Icon = Icon { name: "home", stroke: 2.0, parts: &[Path("M3 10.5 12 3l9 7.5", false), Path("M5 9.5V21h14V9.5", false)] };
pub const GUIDE: Icon = Icon { name: "guide", stroke: 2.0, parts: &[Rect(3.0, 4.0, 18.0, 16.0, 2.0, false), Path("M3 9h18M9 9v11M15 13h3M15 16h3", false)] };
pub const SEARCH: Icon = Icon { name: "search", stroke: 2.0, parts: &[Circle(11.0, 11.0, 7.0, false), Path("m20 20-3.8-3.8", false)] };
pub const LIBRARY: Icon = Icon { name: "library", stroke: 2.0, parts: &[Path("M6 4h12a1 1 0 0 1 1 1v15l-7-4-7 4V5a1 1 0 0 1 1-1Z", false)] };
pub const ADDONS: Icon = Icon {
    name: "addons",
    stroke: 2.0,
    parts: &[Rect(3.0, 3.0, 7.0, 7.0, 1.5, false), Rect(14.0, 3.0, 7.0, 7.0, 1.5, false), Rect(3.0, 14.0, 7.0, 7.0, 1.5, false), Path("M17.5 14v7M14 17.5h7", false)],
};
pub const SETTINGS: Icon = Icon {
    name: "settings",
    stroke: 2.0,
    parts: &[
        Circle(12.0, 12.0, 3.2, false),
        Path("M19.4 15a1.7 1.7 0 0 0 .34 1.87l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.7 1.7 0 0 0-1.87-.34 1.7 1.7 0 0 0-1.03 1.56V21a2 2 0 1 1-4 0v-.09A1.7 1.7 0 0 0 8.98 19.4a1.7 1.7 0 0 0-1.87.34l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.7 1.7 0 0 0 .34-1.87 1.7 1.7 0 0 0-1.56-1.03H3a2 2 0 1 1 0-4h.09A1.7 1.7 0 0 0 4.6 8.98a1.7 1.7 0 0 0-.34-1.87l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.7 1.7 0 0 0 1.87.34H9a1.7 1.7 0 0 0 1.03-1.56V3a2 2 0 1 1 4 0v.09a1.7 1.7 0 0 0 1.03 1.56 1.7 1.7 0 0 0 1.87-.34l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.7 1.7 0 0 0-.34 1.87V9c.22.63.8 1.05 1.56 1.03H21a2 2 0 1 1 0 4h-.09a1.7 1.7 0 0 0-1.51.97Z", false),
    ],
};
pub const CHECK: Icon = Icon { name: "check", stroke: 2.4, parts: &[Path("M5 12.5l4.5 4.5L19 7.5", false)] };

thread_local! {
    static MADE: RefCell<HashMap<(&'static str, u32), u32>> = RefCell::new(HashMap::new());
}

/// Draws `icon` `size` screen pixels square, centred on (cx, cy), in colour `c`.
pub fn draw(r: &mut Renderer, icon: &Icon, cx: f32, cy: f32, size: f32, c: Color) {
    let px = size.round().max(4.0) as u32;
    let tex = MADE.with(|m| {
        *m.borrow_mut().entry((icon.name, px)).or_insert_with(|| {
            let cover = coverage(icon, px as usize);
            let rgba: Vec<u8> = cover.iter().flat_map(|a| [255, 255, 255, *a]).collect();
            r.texture(px as i32, px as i32, crate::gl::RGBA, Some(&rgba))
        })
    });
    let x = (cx - px as f32 / 2.0).round();
    let y = (cy - px as f32 / 2.0).round();
    r.image(tex, x, y, px as f32, px as f32, 0.0, [0.0, 0.0, 1.0, 1.0], c);
}

/// A path as lists of points (each subpath, and whether it was closed), in grid units.
fn flatten(d: &str) -> Vec<(Vec<(f32, f32)>, bool)> {
    let mut toks: Vec<String> = Vec::new();
    let mut num = String::new();
    let flush = |num: &mut String, toks: &mut Vec<String>| {
        if !num.is_empty() {
            toks.push(std::mem::take(num));
        }
    };
    for ch in d.chars() {
        match ch {
            c if c.is_ascii_alphabetic() && c != 'e' => {
                flush(&mut num, &mut toks);
                toks.push(c.to_string());
            }
            '-' if !num.ends_with('e') => {
                flush(&mut num, &mut toks);
                num.push('-');
            }
            '.' if num.contains('.') => {
                flush(&mut num, &mut toks);
                num.push('.');
            }
            ',' | ' ' | '\n' | '\t' => flush(&mut num, &mut toks),
            c => num.push(c),
        }
    }
    flush(&mut num, &mut toks);
    let (mut out, mut cur): (Vec<(Vec<(f32, f32)>, bool)>, Vec<(f32, f32)>) = (Vec::new(), Vec::new());
    let (mut at, mut start, mut cmd, mut i) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32), 'M', 0usize);
    let mut last_ctrl: Option<(f32, f32)> = None;
    let nums = |i: &mut usize, n: usize| -> Option<Vec<f32>> {
        let v: Option<Vec<f32>> = toks.get(*i..*i + n)?.iter().map(|t| t.parse().ok()).collect();
        *i += n;
        v
    };
    while i < toks.len() {
        if toks[i].chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            cmd = toks[i].chars().next().unwrap_or('M');
            i += 1;
            if cmd == 'Z' || cmd == 'z' {
                if !cur.is_empty() {
                    out.push((std::mem::take(&mut cur), true));
                }
                at = start;
                continue;
            }
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { at } else { (0.0, 0.0) };
        let mut ctrl = None;
        match cmd.to_ascii_uppercase() {
            'M' => {
                let Some(v) = nums(&mut i, 2) else { break };
                if cur.len() > 1 {
                    out.push((std::mem::take(&mut cur), false));
                }
                cur.clear();
                at = (ox + v[0], oy + v[1]);
                start = at;
                cur.push(at);
                // Numbers after a move are lines.
                cmd = if rel { 'l' } else { 'L' };
            }
            'L' => {
                let Some(v) = nums(&mut i, 2) else { break };
                at = (ox + v[0], oy + v[1]);
                cur.push(at);
            }
            'H' => {
                let Some(v) = nums(&mut i, 1) else { break };
                at = (if rel { at.0 + v[0] } else { v[0] }, at.1);
                cur.push(at);
            }
            'V' => {
                let Some(v) = nums(&mut i, 1) else { break };
                at = (at.0, if rel { at.1 + v[0] } else { v[0] });
                cur.push(at);
            }
            'C' | 'S' => {
                let s = cmd.to_ascii_uppercase() == 'S';
                let Some(v) = nums(&mut i, if s { 4 } else { 6 }) else { break };
                let c1 = if s { last_ctrl.map_or(at, |(x, y)| (2.0 * at.0 - x, 2.0 * at.1 - y)) } else { (ox + v[0], oy + v[1]) };
                let k = if s { 0 } else { 2 };
                let (c2, end) = ((ox + v[k], oy + v[k + 1]), (ox + v[k + 2], oy + v[k + 3]));
                for n in 1..=16 {
                    let t = n as f32 / 16.0;
                    let u = 1.0 - t;
                    let p = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
                    cur.push((p(at.0, c1.0, c2.0, end.0), p(at.1, c1.1, c2.1, end.1)));
                }
                (at, ctrl) = (end, Some(c2));
            }
            'A' => {
                let Some(v) = nums(&mut i, 7) else { break };
                let end = (ox + v[5], oy + v[6]);
                arc(&mut cur, at, v[0], v[1], v[2], v[3] != 0.0, v[4] != 0.0, end);
                at = end;
            }
            _ => break,
        }
        last_ctrl = ctrl;
    }
    if !cur.is_empty() {
        out.push((cur, false));
    }
    out
}

/// An SVG arc from `p` to `q` (radii, rotation in degrees, the two flags) as points, after SVG's own rules.
#[allow(clippy::too_many_arguments)]
fn arc(out: &mut Vec<(f32, f32)>, p: (f32, f32), rx: f32, ry: f32, rot: f32, large: bool, sweep: bool, q: (f32, f32)) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx < 1e-4 || ry < 1e-4 || (p.0 - q.0).abs() + (p.1 - q.1).abs() < 1e-5 {
        out.push(q);
        return;
    }
    let (sin, cos) = rot.to_radians().sin_cos();
    let (dx, dy) = ((p.0 - q.0) / 2.0, (p.1 - q.1) / 2.0);
    let (x1, y1) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let lam = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lam > 1.0 {
        (rx, ry) = (rx * lam.sqrt(), ry * lam.sqrt());
    }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let mut k = (num / (rx * rx * y1 * y1 + ry * ry * x1 * x1)).sqrt();
    if large == sweep {
        k = -k;
    }
    let (cx1, cy1) = (k * rx * y1 / ry, -k * ry * x1 / rx);
    let (cx, cy) = (cos * cx1 - sin * cy1 + (p.0 + q.0) / 2.0, sin * cx1 + cos * cy1 + (p.1 + q.1) / 2.0);
    let angle = |ux: f32, uy: f32| uy.atan2(ux);
    let a1 = angle((x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut da = angle((-x1 - cx1) / rx, (-y1 - cy1) / ry) - a1;
    if sweep && da < 0.0 {
        da += std::f32::consts::TAU;
    } else if !sweep && da > 0.0 {
        da -= std::f32::consts::TAU;
    }
    let steps = ((da.abs() / 0.12).ceil() as usize).max(2);
    for n in 1..=steps {
        let a = a1 + da * n as f32 / steps as f32;
        let (ex, ey) = (rx * a.cos(), ry * a.sin());
        out.push((cos * ex - sin * ey + cx, sin * ex + cos * ey + cy));
    }
}

/// The icon's coverage on a `size` by `size` square, 0 to 255.
pub fn coverage(icon: &Icon, size: usize) -> Vec<u8> {
    let k = size as f32 / 24.0;
    let mut cover = vec![0f32; size * size];
    let circle = |cx: f32, cy: f32, rad: f32| {
        let n = 48;
        (0..=n).map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            (cx + rad * a.cos(), cy + rad * a.sin())
        }).collect::<Vec<_>>()
    };
    for part in icon.parts {
        let (lines, filled): (Vec<(Vec<(f32, f32)>, bool)>, bool) = match part {
            Path(d, f) => (flatten(d), *f),
            Circle(cx, cy, rad, f) => (vec![(circle(*cx, *cy, *rad), true)], *f),
            Rect(x, y, w, h, rad, f) => (vec![(rounded(*x, *y, *w, *h, *rad), true)], *f),
        };
        if filled {
            let mut ras = ab_glyph_rasterizer::Rasterizer::new(size, size);
            for (pts, _) in &lines {
                for w in pts.windows(2) {
                    ras.draw_line(ab_glyph_rasterizer::point(w[0].0 * k, w[0].1 * k), ab_glyph_rasterizer::point(w[1].0 * k, w[1].1 * k));
                }
                if let (Some(a), Some(b)) = (pts.last(), pts.first()) {
                    ras.draw_line(ab_glyph_rasterizer::point(a.0 * k, a.1 * k), ab_glyph_rasterizer::point(b.0 * k, b.1 * k));
                }
            }
            ras.for_each_pixel_2d(|x, y, a| {
                let c = &mut cover[y as usize * size + x as usize];
                *c = c.max(a.clamp(0.0, 1.0));
            });
            continue;
        }
        // A stroke: how far each pixel is from the line, against half its width (round ends and joins for free).
        let half = icon.stroke * k / 2.0;
        let mut segs: Vec<((f32, f32), (f32, f32))> = Vec::new();
        for (pts, closed) in &lines {
            let pts: Vec<(f32, f32)> = pts.iter().map(|(x, y)| (x * k, y * k)).collect();
            segs.extend(pts.windows(2).map(|w| (w[0], w[1])));
            if *closed {
                if let (Some(a), Some(b)) = (pts.last(), pts.first()) {
                    segs.push((*a, *b));
                }
            }
            if pts.len() == 1 {
                segs.push((pts[0], pts[0]));
            }
        }
        for ((ax, ay), (bx, by)) in segs {
            let reach = half + 1.5;
            let (x0, x1) = ((ax.min(bx) - reach).floor().max(0.0) as usize, ((ax.max(bx) + reach).ceil() as usize).min(size));
            let (y0, y1) = ((ay.min(by) - reach).floor().max(0.0) as usize, ((ay.max(by) + reach).ceil() as usize).min(size));
            let (dx, dy) = (bx - ax, by - ay);
            let len2 = (dx * dx + dy * dy).max(1e-6);
            for y in y0..y1 {
                for x in x0..x1 {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let t = (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0);
                    let (qx, qy) = (ax + t * dx - px, ay + t * dy - py);
                    let a = (half + 0.5 - (qx * qx + qy * qy).sqrt()).clamp(0.0, 1.0);
                    let c = &mut cover[y * size + x];
                    *c = c.max(a);
                }
            }
        }
    }
    cover.iter().map(|a| (a * 255.0).round() as u8).collect()
}

/// A rounded rectangle's outline as points (corners as quarter circles).
fn rounded(x: f32, y: f32, w: f32, h: f32, rad: f32) -> Vec<(f32, f32)> {
    let r = rad.min(w / 2.0).min(h / 2.0);
    let mut out = Vec::new();
    for (cx, cy, from) in [(x + w - r, y + r, -90.0f32), (x + w - r, y + h - r, 0.0), (x + r, y + h - r, 90.0), (x + r, y + r, 180.0)] {
        for n in 0..=8 {
            let a = (from + 90.0 * n as f32 / 8.0).to_radians();
            out.push((cx + r * a.cos(), cy + r * a.sin()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_read_as_a_browser_reads_them() {
        // Relative moves with numbers run together, lines after a move, a close.
        let p = flatten("m8 4-3 3 3 3");
        assert_eq!(p, vec![(vec![(8.0, 4.0), (5.0, 7.0), (8.0, 10.0)], false)]);
        let p = flatten("M7 5h4v14H7zM13 5h4v14h-4z");
        assert_eq!(p.len(), 2);
        assert!(p.iter().all(|(_, closed)| *closed));
        assert_eq!(p[1].0[2], (17.0, 19.0));
        // A half circle by an arc ends where it says and passes the far side.
        let p = flatten("M11 17a5 5 0 1 0 0-10");
        let pts = &p[0].0;
        assert!((pts.last().unwrap().0 - 11.0).abs() < 1e-3 && (pts.last().unwrap().1 - 7.0).abs() < 1e-3);
        assert!(pts.iter().any(|(x, _)| *x > 15.9), "the arc bulges to the right: {pts:?}");
        let dot = &flatten("M12 8h.01")[0].0;
        assert!(dot.len() == 2 && dot[0] == (12.0, 8.0) && (dot[1].0 - 12.01).abs() < 1e-4);
    }

    #[test]
    fn every_icon_draws_with_smooth_edges() {
        for icon in [BACK, INFO, REWIND, FORWARD, PLAY, PAUSE, NEXT, SUBTITLES, AUDIO, QUALITY, SPEED, SLEEP, PARTY, PICTURE, CHAPTERS, CHECK] {
            let c = coverage(&icon, 50);
            let solid = c.iter().filter(|a| **a == 255).count();
            let soft = c.iter().filter(|a| **a > 0 && **a < 255).count();
            assert!(solid > 20 && soft > 10, "{}: {solid} solid, {soft} soft", icon.name);
        }
        // The pause bars are filled, with nothing between them.
        let c = coverage(&PAUSE, 24);
        assert_eq!(c[12 * 24 + 9], 255);
        assert_eq!(c[12 * 24 + 12], 0);
    }
}
