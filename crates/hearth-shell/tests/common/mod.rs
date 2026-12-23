//! Runs checks written in QML.

use std::pin::Pin;

use cxx_qt::casting::Upcast;
use cxx_qt_lib::{QByteArray, QCoreApplication, QQmlApplicationEngine, QQmlEngine, QUrl};

/// Loads the document `source`, called `name` in its messages, and returns
/// the number of checks that failed, with which it exits.
pub fn failed_checks(name: &str, source: &str) -> Option<i32> {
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
        engine.load_data(&QByteArray::from(source), &QUrl::from(name));
    }
    app.as_mut().map(|app| app.exec())
}
