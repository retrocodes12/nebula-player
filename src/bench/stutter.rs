//! Stutter on the TV, written to the log: of the frames drawn one after another
//! while something moves (a row sliding, the page gliding), how many came late
//! and how late the worst was. A summary every 20 seconds of motion that had a
//! late frame in it, so a report of "it stutters while scrolling" can be read
//! back from the TV's log instead of guessed at.
use std::sync::Mutex;

/// A frame later than this after the one before it, while moving, is late (three frames at 60 a second).
const LATE_MS: f32 = 50.0;
/// Seconds of motion between summaries.
const EVERY: f32 = 20.0;

#[derive(Default)]
struct Tally {
    was_moving: bool,
    frames: u32,
    late: u32,
    worst: f32,
    worst_work: f32,
    moving_for: f32,
}

static TALLY: Mutex<Option<Tally>> = Mutex::new(None);

/// One frame shown: the time since the frame before (ms), the time spent drawing it (ms), and whether it was drawn
/// because something moves.
pub fn frame(gap: Option<f32>, work: f32, moving: bool) {
    let mut lock = TALLY.lock().unwrap_or_else(|e| e.into_inner());
    let t = lock.get_or_insert_with(Tally::default);
    let counted = t.was_moving && moving;
    t.was_moving = moving;
    let Some(gap) = gap.filter(|_| counted) else { return };
    t.frames += 1;
    t.moving_for += gap / 1000.0;
    t.worst_work = t.worst_work.max(work);
    if gap > LATE_MS {
        t.late += 1;
        t.worst = t.worst.max(gap);
    }
    if let Some(line) = summary(t) {
        crate::log(&line);
    }
}

/// The line to log when a summary is due (and resets the tally for the next one), else nothing.
fn summary(t: &mut Tally) -> Option<String> {
    if t.moving_for < EVERY {
        return None;
    }
    let line = (t.late > 0).then(|| {
        format!(
            "frames: {} of {} frames while moving came late (over {LATE_MS:.0} ms), the worst {:.0} ms; drawing took at most {:.1} ms",
            t.late, t.frames, t.worst, t.worst_work
        )
    });
    *t = Tally { was_moving: t.was_moving, ..Tally::default() };
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_frames_are_counted_only_in_motion() {
        let mut t = Tally { was_moving: true, ..Tally::default() };
        for _ in 0..1199 {
            t.frames += 1;
            t.moving_for += 0.0167;
        }
        (t.late, t.worst, t.worst_work) = (3, 140.0, 12.5);
        let line = summary(&mut t).expect("twenty seconds of motion with late frames");
        assert!(line.contains("3 of 1199") && line.contains("140 ms"), "{line}");
        assert_eq!((t.frames, t.late), (0, 0));
        // Smooth motion says nothing.
        t.moving_for = 21.0;
        assert_eq!(summary(&mut t), None);
    }
}
