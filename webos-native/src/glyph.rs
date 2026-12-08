//! The spinner the player shows while a stream opens or waits. (Its icons are the web player's own, `vicon.rs`.)
use crate::render::{Color, Renderer};
use std::f32::consts::PI;

pub fn spinner(r: &mut Renderer, cx: f32, cy: f32, radius: f32, th: f32, turn: f32, c: Color) {
    r.arc(cx, cy, radius, turn, turn + PI * 1.4, th, c);
}
