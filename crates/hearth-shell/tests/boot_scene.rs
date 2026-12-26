//! The boot scene: its flame lights, goes out as the console stops, and draws
//! nothing more once it is out or hidden.

mod common;

#[test]
fn the_flame_lights_and_goes_out() {
    let failed = common::failed_checks("boot_scene.qml", include_str!("boot_scene.qml"));
    assert_eq!(failed, Some(0));
}
