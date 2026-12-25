//! Pictures of pages drawn with the real components of Hearth: the gallery of the
//! charter (`docs/design/charter.md`), and the mockups that start from it.
//!
//! ```sh
//! cargo run -p hearth-shell --example gallery -- --out <dir> [--size 1280x800]... [page.qml]...
//! ```
//!
//! Without a page, it draws its own, in `pages/`. A page is an `Item` with the
//! properties `metrics` and `shell`; its size is that of the screen.

#[path = "../../tests/text_fits/console.rs"]
#[expect(dead_code, reason = "a page needs a console at home, and no more")]
mod console;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::ExitCode;

use clap::Parser;
use cxx_qt::QObject;
use cxx_qt::casting::Upcast;
use cxx_qt_lib::{
    QGuiApplication, QList, QMap, QMapPair_QString_QVariant, QObjectMutPtr, QQmlApplicationEngine,
    QString, QStringList, QUrl, QVariant,
};
use hearth_shell::settings::UiScale;

use console::Console;

const PAGES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/gallery/pages");
const STAGE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/gallery/stage.qml");

#[derive(Parser)]
struct Options {
    /// Where the pictures go, as `<page>-<size>.png`.
    #[arg(long)]
    out: PathBuf,
    /// A size of screen; those of a television and of a handheld without any.
    #[arg(long = "size", default_values = ["1920x1080", "1280x800"])]
    sizes: Vec<String>,
    pages: Vec<PathBuf>,
}

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let options = Options::parse();
    std::fs::create_dir_all(&options.out)?;
    let pages = if options.pages.is_empty() {
        own_pages()?
    } else {
        options.pages
    };
    let pages = pages
        .iter()
        .map(|page| local_url(&page.canonicalize()?))
        .collect::<Result<Vec<_>, _>>()?;

    hearth_shell::bridge::init();
    let mut app = QGuiApplication::new();
    let mut console = Console::new(3, UiScale::Standard)?;
    let mut properties = QMap::<QMapPair_QString_QVariant>::default();
    let out = format!("{}/", local_url(&options.out.canonicalize()?)?);
    for (name, value) in [
        ("shell", QVariant::from(&object(&mut console))),
        ("out", QVariant::from(&QString::from(out))),
        ("sizes", list(&options.sizes)),
        ("pages", list(&pages)),
    ] {
        properties.insert(name.into(), value);
    }
    let mut engine = QQmlApplicationEngine::new();
    let mut engine = engine.pin_mut();
    engine.as_mut().set_initial_properties(&properties);
    engine
        .as_mut()
        .on_object_creation_failed(|_, url| panic!("{url} did not load"))
        .release();
    engine.load(&QUrl::from_local_file(&STAGE.into()));
    let failed = app.pin_mut().exec() != 0;
    Ok(ExitCode::from(u8::from(failed)))
}

fn own_pages() -> std::io::Result<Vec<PathBuf>> {
    let mut pages = std::fs::read_dir(PAGES)?
        .map(|entry| Ok(entry?.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    pages.sort();
    Ok(pages)
}

fn local_url(path: &Path) -> Result<String, Box<dyn Error>> {
    let path = path.to_str().ok_or("a path is not UTF-8")?;
    Ok(QUrl::from_local_file(&path.into()).to_string())
}

fn list(texts: &[String]) -> QVariant {
    let texts: Vec<_> = texts.iter().map(QString::from).collect();
    QVariant::from(&QStringList::from(&QList::from(texts)))
}

/// The controller of the console as QML takes it.
fn object(console: &mut Console) -> QObjectMutPtr {
    let model: Pin<&mut hearth_shell::bridge::controller::ffi::QAbstractListModel> =
        console.controller.pin_mut().upcast_pin();
    let object: Pin<&mut QObject> = model.upcast_pin();
    // SAFETY: `main` drops the engine, declared last, before the console, which it
    // does not touch while the engine runs.
    #[allow(unsafe_code)]
    unsafe {
        QObjectMutPtr::from_raw(std::ptr::from_mut(object.get_unchecked_mut()))
    }
}
