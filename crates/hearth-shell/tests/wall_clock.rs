//! The wall clock, as QML sees it: it takes a time zone and an hour cycle at
//! once.

mod common;

#[test]
fn the_wall_clock_follows_its_time_zone_and_hour_cycle() {
    let failed = common::failed_checks("wall_clock.qml", include_str!("wall_clock.qml"));
    assert_eq!(failed, Some(0));
}
