//! Which quality of the picture to fetch: the best the line carries. A line
//! that falls behind gets a lighter stream before the reserve runs dry, and
//! the better one back once there is room to spare.
use super::mpd::Rep;
use std::collections::VecDeque;

/// What the line carried lately: the fetches of the last pieces, as (began, ended, bytes), in seconds.
#[derive(Default)]
pub struct Meter {
    done: VecDeque<(f64, f64, u64)>,
}

impl Meter {
    /// Notes a fetched piece. Small ones say more about the wait for an answer than about the line.
    pub fn note(&mut self, began: f64, ended: f64, bytes: u64) {
        if bytes >= 64 << 10 {
            self.done.push_back((began, ended, bytes));
            if self.done.len() > 8 {
                self.done.pop_front();
            }
        }
    }

    /// Bits a second over the time those fetches were under way (side by side counts once).
    pub fn rate(&self) -> Option<f64> {
        let mut spans: Vec<(f64, f64)> = self.done.iter().map(|d| (d.0, d.1)).collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut busy, mut until) = (0.0, f64::MIN);
        for (from, to) in spans {
            busy += (to - from.max(until)).max(0.0);
            until = until.max(to);
        }
        (busy > 0.2).then(|| self.done.iter().map(|d| d.2).sum::<u64>() as f64 * 8.0 / busy)
    }
}

/// The qualities the picture may move between, lightest first: those of the chosen one's kind, no larger than it.
pub fn ladder(all: &[Rep], best: &Rep) -> Vec<Rep> {
    let kind = |r: &Rep| r.codecs.chars().take(4).collect::<String>();
    let mut out: Vec<Rep> = all.iter().filter(|r| kind(r) == kind(best) && r.height <= best.height && r.bandwidth <= best.bandwidth).cloned().collect();
    out.sort_by_key(|r| r.bandwidth);
    out.dedup_by_key(|r| r.bandwidth);
    out
}

/// The rung to fetch from next. `rates`: the rungs' bit rates, lightest first; `line`: what the line
/// carried lately; `held`: seconds of frames waiting to be played.
pub fn choose(rates: &[u64], now: usize, line: Option<f64>, held: f64, live: bool) -> usize {
    let (Some(line), Some(at)) = (line, rates.get(now)) else { return now };
    // Falling behind: this quality arrives barely as fast as it plays and little is held.
    if line < *at as f64 * 1.15 && held < 12.0 {
        return rates.iter().rposition(|r| (*r as f64) <= line * 0.75).unwrap_or(0).min(now);
    }
    // Room to spare: one rung up, when the next would still arrive well faster than it plays.
    let spare = if live { 0.55 } else { 0.7 };
    if (held >= 20.0 || live) && rates.get(now + 1).is_some_and(|next| (*next as f64) <= line * spare) {
        return now + 1;
    }
    now
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: [u64; 5] = [400_000, 1_200_000, 2_500_000, 4_500_000, 8_000_000];

    #[test]
    fn a_slow_line_gets_a_lighter_picture_before_the_reserve_is_gone() {
        // 3 Mb/s cannot carry 8: with little held, down to what fits in three quarters of the line.
        assert_eq!(choose(&RATES, 4, Some(3_000_000.0), 5.0, false), 1);
        // With plenty held there is no hurry.
        assert_eq!(choose(&RATES, 4, Some(3_000_000.0), 40.0, false), 4);
        // A line slower than the lightest stream still gets the lightest.
        assert_eq!(choose(&RATES, 2, Some(200_000.0), 1.0, false), 0);
        // Nothing measured yet: stay.
        assert_eq!(choose(&RATES, 4, None, 0.0, false), 4);
    }

    #[test]
    fn a_fast_line_climbs_one_rung_at_a_time_and_does_not_flap() {
        assert_eq!(choose(&RATES, 1, Some(20_000_000.0), 30.0, false), 2);
        // Not while little is held, in a film.
        assert_eq!(choose(&RATES, 1, Some(20_000_000.0), 6.0, false), 1);
        // A live stream never holds much: it climbs on the line alone, and what it climbed to is not left at once.
        assert_eq!(choose(&RATES, 2, Some(9_000_000.0), 8.0, true), 3);
        assert_eq!(choose(&RATES, 3, Some(9_000_000.0), 8.0, true), 3);
    }

    #[test]
    fn the_line_is_measured_over_the_time_fetches_were_under_way() {
        let mut m = Meter::default();
        assert_eq!(m.rate(), None);
        // Two megabytes side by side over the same two seconds, then idle, then one more over one second.
        m.note(0.0, 2.0, 1 << 20);
        m.note(0.0, 2.0, 1 << 20);
        m.note(10.0, 11.0, 1 << 20);
        m.note(10.0, 10.1, 100);
        assert_eq!(m.rate().map(|r| r.round()), Some((3u64 << 20) as f64 * 8.0 / 3.0).map(f64::round));
    }

    #[test]
    fn the_ladder_holds_the_chosen_kind_up_to_the_chosen_quality() {
        let rep = |id: &str, codecs: &str, height: u32, bandwidth: u64| Rep { id: id.into(), codecs: codecs.into(), height, bandwidth, ..Rep::default() };
        let all = [rep("a", "avc1.64001f", 720, 2_500_000), rep("b", "avc1.640028", 1080, 8_000_000), rep("c", "hvc1.1.6", 1080, 5_000_000), rep("d", "avc1.640033", 2160, 20_000_000), rep("e", "avc1.42c00d", 180, 400_000)];
        let got: Vec<String> = ladder(&all, &all[1]).into_iter().map(|r| r.id).collect();
        assert_eq!(got, ["e", "a", "b"]);
    }
}
