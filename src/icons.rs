//! The rail's icons, as strokes on a 24-unit grid (the same drawings as the
//! web player's SVGs).
use crate::render::{Color, Renderer};

pub enum Shape {
    Line(f32, f32, f32, f32),
    /// An outline: left, top, width, height, corner radius (outer edge).
    Ring(f32, f32, f32, f32, f32),
}
use Shape::{Line, Ring};

const HOME: &[Shape] = &[Line(3.0, 10.5, 12.0, 3.0), Line(12.0, 3.0, 21.0, 10.5), Line(5.0, 9.5, 5.0, 21.0), Line(5.0, 21.0, 19.0, 21.0), Line(19.0, 21.0, 19.0, 9.5)];
const SEARCH: &[Shape] = &[Ring(3.0, 3.0, 16.0, 16.0, 8.0), Line(20.0, 20.0, 16.2, 16.2)];
const LIBRARY: &[Shape] = &[Line(6.0, 4.0, 18.0, 4.0), Line(18.0, 4.0, 19.0, 5.0), Line(19.0, 5.0, 19.0, 20.0), Line(19.0, 20.0, 12.0, 16.0), Line(12.0, 16.0, 5.0, 20.0), Line(5.0, 20.0, 5.0, 5.0), Line(5.0, 5.0, 6.0, 4.0)];
const ADDONS: &[Shape] = &[Ring(2.0, 2.0, 9.0, 9.0, 2.5), Ring(13.0, 2.0, 9.0, 9.0, 2.5), Ring(2.0, 13.0, 9.0, 9.0, 2.5), Line(17.5, 14.0, 17.5, 21.0), Line(14.0, 17.5, 21.0, 17.5)];
const SETTINGS: &[Shape] = &[
    Ring(8.0, 8.0, 8.0, 8.0, 4.0),
    Ring(4.0, 4.0, 16.0, 16.0, 8.0),
    Line(12.0, 1.8, 12.0, 3.6),
    Line(12.0, 20.4, 12.0, 22.2),
    Line(1.8, 12.0, 3.6, 12.0),
    Line(20.4, 12.0, 22.2, 12.0),
    Line(4.8, 4.8, 6.1, 6.1),
    Line(17.9, 17.9, 19.2, 19.2),
    Line(4.8, 19.2, 6.1, 17.9),
    Line(17.9, 6.1, 19.2, 4.8),
];

/// A compass: Discover.
const DISCOVER: &[Shape] = &[Ring(2.0, 2.0, 20.0, 20.0, 10.0), Line(16.24, 7.76, 14.12, 14.12), Line(14.12, 14.12, 7.76, 16.24), Line(7.76, 16.24, 9.88, 9.88), Line(9.88, 9.88, 16.24, 7.76)];

/// A screen with a time line across it: the guide.
const GUIDE: &[Shape] = &[Ring(2.0, 4.0, 20.0, 16.0, 3.0), Line(2.0, 9.0, 22.0, 9.0), Line(9.0, 9.0, 9.0, 20.0), Line(12.0, 14.5, 18.0, 14.5)];

pub const RAIL: [&[Shape]; 7] = [HOME, SEARCH, DISCOVER, LIBRARY, GUIDE, ADDONS, SETTINGS];

/// Draws an icon centred on (cx, cy); `u` = pixels per grid unit.
pub fn draw(r: &mut Renderer, icon: &[Shape], cx: f32, cy: f32, u: f32, c: Color) {
    let (ox, oy) = (cx - 12.0 * u, cy - 12.0 * u);
    for shape in icon {
        match *shape {
            Line(x1, y1, x2, y2) => r.line(ox + x1 * u, oy + y1 * u, ox + x2 * u, oy + y2 * u, 2.0 * u, c),
            Ring(x, y, w, h, rad) => r.ring(ox + x * u, oy + y * u, w * u, h * u, rad * u, 2.0 * u, c),
        }
    }
}
