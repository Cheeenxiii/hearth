//! Compiles the translations of the interface with Qt's `lrelease`.

use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    hearth_qt_build::Qt::find()?.compile_translations()
}
