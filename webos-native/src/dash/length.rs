//! The length a joined stream tells the television it has.
//!
//! A joined stream has no size (it is made as it plays). LG's player appears
//! to take that for 2^64 - 1 bytes and to work out the stream's rate from it:
//! the size divided by the length in whole seconds, times eight, kept in 32
//! signed bits. For about half of all lengths that comes out below zero and
//! the player reports 2147483647 instead.
//!
//! Measured on one LG TV (webOS 6, 2026-11-30): all ten plays it reported that
//! for had sound and a black picture, all seven it did not had a picture. Six
//! film lengths were then worked out before they were tried, and the TV's
//! numbers were those to the last digit. Live streams were told no length, so
//! the player made one up at each opening: two of three fitted the length it
//! reported, the third (31 s) fitted 32 s.
//!
//! The length told is therefore one whose rate comes out above zero. What the
//! app itself shows is the manifest's own length, not this one.

/// How much longer than its first picture's time a live stream is said to be, in seconds.
const LIVE: f64 = 24.0 * 3600.0;
/// Not so little that the player could take the stream for a trickle.
const LEAST: i32 = 10_000_000;

/// The rate the television works out for a stream of this many whole seconds and no known size.
fn rate(secs: u64) -> i32 {
    (u64::MAX / secs.max(1)).wrapping_mul(8) as i32
}

/// The shortest safe length of at least `secs`, a quarter of a second over a whole one so that no rounding
/// takes it to the second before.
fn safe(secs: f64) -> f64 {
    let (mut whole, mut step) = (secs.max(1.0).ceil() as u64, 1);
    for tries in 1..10_000 {
        if rate(whole) >= LEAST {
            break;
        }
        whole += step;
        // For clocks that count from 1970 the rate hardly changes from one second to the next.
        if tries % 64 == 0 {
            step *= 2;
        }
    }
    whole as f64 + 0.25
}

/// What a film of `total` seconds is said to last.
pub fn film(total: f64) -> f64 {
    safe(total)
}

/// What a live stream is said to last when its first piece plays at `at` on the stream's own clock.
pub fn live(at: f64) -> f64 {
    safe(at.max(0.0) + LIVE)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the television reports it: the rate, or the largest number there is when it came out below zero.
    fn told(secs: u64) -> i32 {
        if rate(secs) < 0 { i32::MAX } else { rate(secs) }
    }

    #[test]
    fn the_rates_an_lg_tv_reported_are_worked_out() {
        for (secs, rate) in [(60, 572_662_304), (88, 1_561_806_288), (99, 1_388_272_256), (139, 1_544_952_264), (175, 441_768_064), (1_796_016_924, 562_972_144)] {
            assert_eq!(told(secs), rate, "{secs} s");
        }
        for secs in [32, 100, 135, 174, 184, 39_366, 39_372] {
            assert_eq!(told(secs), i32::MAX, "{secs} s");
        }
    }

    #[test]
    fn every_length_told_is_safe_and_hardly_longer() {
        for total in (1..40_000).map(|t| t as f64 * 0.73) {
            let said = film(total);
            assert!(said > total && said - total < 60.0, "{total} s told as {said}");
            assert!(rate(said as u64) >= LEAST, "{total} s told as {said}");
        }
        assert_eq!(film(184.469), 186.25);
        assert_eq!(film(175.0), 175.25);
    }

    #[test]
    fn a_live_stream_is_told_to_last_a_day_more() {
        for at in [0.0, 24.0, 20_818.3, 39_356.3, 1_796_016_924.0] {
            let said = live(at);
            assert!(said >= at + LIVE && rate(said as u64) >= LEAST, "{at} s told as {said}");
        }
        assert!(live(39_356.3) < 39_356.3 + LIVE + 60.0);
    }
}
