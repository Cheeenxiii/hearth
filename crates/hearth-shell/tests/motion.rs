//! The movements that answer the player: how far they go, and that they
//! settle where they should.

mod common;

#[test]
fn the_interface_answers_and_settles() {
    let failed = common::failed_checks("motion.qml", include_str!("motion.qml"));
    assert_eq!(failed, Some(0));
}
