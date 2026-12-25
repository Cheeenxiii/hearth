//! Pictures of pages drawn with the real components of Hearth: the gallery of the
//! charter (`docs/design/charter.md`), and the mockups that start from it.
//!
//! ```sh
//! cargo run -p hearth-shell --example gallery -- --out <dir> [--size 1280x800]... [page.qml]...
//! ```
//!
//! Without a page, it draws its own, in `pages/`. A page is an `Item` with the
//! properties `metrics` and `shell`; its size is that of the screen. The pieces of
//! those in `pages/` are the module `Gallery`.

#[path = "../../tests/text_fits/console.rs"]
#[expect(dead_code, reason = "a page needs a console at home, and no more")]
mod console;

use std::error::Error;
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use cxx_qt_lib::{
    QGuiApplication, QList, QMap, QMapPair_QString_QVariant, QQmlApplicationEngine, QString,
    QStringList, QUrl, QVariant,
};
use hearth_shell::settings::UiScale;

use console::Console;

/// Holds the module `Gallery`, which a page imports wherever it is.
const MODULES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/gallery");
const PAGES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/gallery/pages");
const STAGE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/gallery/stage.qml");

#[derive(Parser)]
struct Options {
    /// Where the pictures go, as `<page>-<size>.png`.
    #[arg(long)]
    out: PathBuf,
    /// A size of screen, with its millimetres for a built-in panel: `640x480@70x53`;
    /// those of a television and of a handheld without any.
    #[arg(long = "size", value_parser = size, default_values = ["1920x1080", "1280x800"])]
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
        ("shell", QVariant::from(&console.object())),
        ("out", QVariant::from(&QString::from(out))),
        ("sizes", list(&options.sizes)),
        ("pages", list(&pages)),
    ] {
        properties.insert(name.into(), value);
    }
    let mut engine = QQmlApplicationEngine::new();
    let mut engine = engine.pin_mut();
    engine.as_mut().add_import_path(&MODULES.into());
    engine.as_mut().set_initial_properties(&properties);
    engine
        .as_mut()
        .on_object_creation_failed(|_, url| panic!("{url} did not load"))
        .release();
    engine.load(&QUrl::from_local_file(&STAGE.into()));
    let failed = app.pin_mut().exec() != 0;
    Ok(ExitCode::from(u8::from(failed)))
}

/// A size as `stage.qml` reads it.
fn size(text: &str) -> Result<String, String> {
    let side = |side: &str| side.parse::<NonZeroU16>().is_ok();
    let sides = |size: &str| {
        size.split_once('x')
            .is_some_and(|(width, height)| side(width) && side(height))
    };
    if text.split('@').count() > 2 || !text.split('@').all(sides) {
        return Err("a size is a width and a height, as in 1280x800 or 640x480@70x53".into());
    }
    Ok(text.to_owned())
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
