//! Filled outlines from path text ("M 1 2 L 3 4 C … Z", absolute commands only),
//! drawn into a square of coverage for the GPU.
use ab_glyph_rasterizer::{point, Rasterizer};

/// The path `d`, drawn on a `view` by `view` square, filled into `size` by `size` pixels of coverage.
pub fn fill(d: &str, view: f32, size: usize) -> Vec<u8> {
    let k = size as f32 / view;
    let mut r = Rasterizer::new(size, size);
    let mut nums: Vec<f32> = Vec::new();
    let (mut cmd, mut at, mut start) = (' ', point(0.0, 0.0), point(0.0, 0.0));
    let step = |cmd: char, n: &mut Vec<f32>, at: &mut ab_glyph_rasterizer::Point, start: &mut ab_glyph_rasterizer::Point, r: &mut Rasterizer| {
        let need = match cmd {
            'M' | 'L' => 2,
            'C' => 6,
            _ => return,
        };
        if n.len() < need {
            return;
        }
        let p = |i: usize| point(n[i] * k, n[i + 1] * k);
        match cmd {
            'M' => (*at, *start) = (p(0), p(0)),
            'L' => {
                r.draw_line(*at, p(0));
                *at = p(0);
            }
            _ => {
                r.draw_cubic(*at, p(0), p(2), p(4));
                *at = p(4);
            }
        }
        n.clear();
    };
    for token in d.split_whitespace() {
        match token.parse::<f32>() {
            Ok(v) => {
                nums.push(v);
                // A command's numbers may repeat without the letter: a move then goes on as lines.
                step(cmd, &mut nums, &mut at, &mut start, &mut r);
                if nums.is_empty() && cmd == 'M' {
                    cmd = 'L';
                }
            }
            Err(_) => {
                let c = token.chars().next().unwrap_or(' ');
                if c == 'Z' {
                    r.draw_line(at, start);
                    at = start;
                }
                cmd = c;
                nums.clear();
            }
        }
    }
    let mut out = vec![0u8; size * size];
    r.for_each_pixel_2d(|x, y, cover| out[y as usize * size + x as usize] = (cover.clamp(0.0, 1.0) * 255.0) as u8);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_is_filled_and_its_outside_left_empty() {
        let px = fill("M 6 6 L 18 6 L 18 18 L 6 18 Z", 24.0, 48);
        let at = |x: usize, y: usize| px[y * 48 + x];
        assert_eq!(at(24, 24), 255);
        assert_eq!(at(4, 4), 0);
        assert_eq!(at(44, 24), 0);
        // Half of the square's 48 by 48 pixels' quarter: 24 by 24 covered.
        assert_eq!(px.iter().filter(|p| **p == 255).count(), 24 * 24);
    }

    #[test]
    fn every_profile_picture_draws_something() {
        for (name, d) in crate::who_pics::PICS {
            let covered = fill(d, 24.0, 64).iter().filter(|p| **p > 128).count();
            assert!(covered > 200 && covered < 64 * 64 - 200, "{name}: {covered}");
        }
    }
}
