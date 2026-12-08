//! The player's small sums.
use super::*;

#[test]
fn clocks() {
    assert_eq!(clock(0), "0:00");
    assert_eq!(clock(75_000), "1:15");
    assert_eq!(clock(3_725_000), "1:02:05");
    assert_eq!(clock(-5), "0:00");
}

#[test]
fn jumps_stay_inside_the_film() {
    assert_eq!(jump(5_000, -10_000, Some(60_000)), 0);
    assert_eq!(jump(40_000, 30_000, Some(60_000)), 55_000);
    assert_eq!(jump(40_000, 30_000, None), 70_000);
    assert_eq!(jump(1_000, 30_000, Some(3_000)), 0);
}

#[test]
fn speeds_read_as_the_web_player_writes_them() {
    assert_eq!(rate_name(1.0), "1×");
    assert_eq!(rate_name(1.25), "1.25×");
    assert_eq!(rate_name(0.5), "0.5×");
}
