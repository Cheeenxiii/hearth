//! The wall clock, as QML sees it: it takes a time zone and an hour cycle at
//! once.

use std::pin::Pin;

use cxx_qt::casting::Upcast;
use cxx_qt_lib::{QByteArray, QCoreApplication, QQmlApplicationEngine, QQmlEngine, QUrl};

/// Ends with the number of checks that failed.
const CHECKS: &str = include_str!("wall_clock.qml");

#[test]
fn the_wall_clock_follows_its_time_zone_and_hour_cycle() {
    hearth_shell::bridge::init();
    let mut app = QCoreApplication::new();
    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine
            .on_object_creation_failed(|engine, _| {
                let engine: Pin<&mut QQmlEngine> = engine.upcast_pin();
                engine.exit(-1);
            })
            .release();
    }
    if let Some(engine) = engine.as_mut() {
        engine.load_data(&QByteArray::from(CHECKS), &QUrl::from("wall_clock.qml"));
    }
    assert_eq!(app.as_mut().map(|app| app.exec()), Some(0));
}
