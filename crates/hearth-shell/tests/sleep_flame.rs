//! The flame around a sleep: it calms down, rises, and shows its embers at once
//! to a console that may be suspended at once.

mod common;

#[test]
fn the_flame_calms_down_and_rises() {
    let failed = common::failed_checks("sleep_flame.qml", include_str!("sleep_flame.qml"));
    assert_eq!(failed, Some(0));
}
