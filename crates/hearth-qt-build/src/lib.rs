//! What the build scripts of the shell, of the programs that take its place and
//! of the design module share: Qt's own tools, the `hearth_shell_v1` client generated
//! from the protocol XML, and the compiled translations.

use std::env;
use std::error::Error;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use hearth_linguist::Translation;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// The Qt found through qmake: `QMAKE`, or `qmake6` or `qmake` on `PATH`.
pub struct Qt {
    qmake: PathBuf,
}

impl Qt {
    pub fn find() -> Result<Self> {
        println!("cargo:rerun-if-env-changed=QMAKE");
        if let Some(qmake) = env::var_os("QMAKE") {
            return Ok(Self {
                qmake: qmake.into(),
            });
        }
        ["qmake6", "qmake"]
            .into_iter()
            .find(|qmake| {
                Command::new(qmake)
                    .arg("-v")
                    .output()
                    .is_ok_and(|out| out.status.success())
            })
            .map(|qmake| Self {
                qmake: qmake.into(),
            })
            .ok_or_else(|| "qmake not found: set QMAKE or put qmake6 on PATH".into())
    }

    fn query(&self, variable: &str) -> Result<String> {
        let mut command = Command::new(&self.qmake);
        command.args(["-query", variable]);
        Ok(String::from_utf8(run(&mut command)?)?.trim().to_owned())
    }

    /// Generates the client of the protocol at `xml` and links its C part.
    pub fn wayland_client(&self, xml: &Path) -> Result<WaylandClient> {
        let name = xml
            .file_stem()
            .and_then(|name| name.to_str())
            .ok_or("a protocol without a name")?;
        let directory = out_dir()?.join("wayland");
        fs::create_dir_all(&directory)?;
        let code = directory.join(format!("{name}-protocol.c"));
        for (mode, file) in [
            (
                "client-header",
                directory.join(format!("wayland-{name}-client-protocol.h")),
            ),
            ("private-code", code.clone()),
        ] {
            run(Command::new("wayland-scanner").arg(mode).arg(xml).arg(file))?;
        }
        let scanner = Path::new(&self.query("QT_HOST_LIBEXECS")?).join("qtwaylandscanner");
        let source = directory.join(format!("qwayland-{name}.cpp"));
        for (mode, file) in [
            (
                "client-header",
                directory.join(format!("qwayland-{name}.h")),
            ),
            ("client-code", source.clone()),
        ] {
            fs::write(file, run(Command::new(&scanner).arg(mode).arg(xml))?)?;
        }
        cc::Build::new()
            .file(code)
            .compile(&format!("{name}-protocol"));
        println!("cargo:rustc-link-lib=wayland-client");
        println!("cargo:rerun-if-changed={}", xml.display());

        // QtWaylandClient's window and screen classes are private API; their
        // headers include those of QtGui, QtCore and QtWaylandGlobal.
        let headers = PathBuf::from(self.query("QT_INSTALL_HEADERS")?);
        let version = self.query("QT_VERSION")?;
        let mut includes = vec![directory];
        for module in ["QtCore", "QtGui", "QtWaylandGlobal", "QtWaylandClient"] {
            let private = headers.join(module).join(&version);
            includes.extend([private.join(module), private]);
        }
        Ok(WaylandClient { source, includes })
    }
}

/// A generated Wayland client: its C++ source, and the directories of its
/// headers and of those of QtWaylandClient it needs.
pub struct WaylandClient {
    pub source: PathBuf,
    pub includes: Vec<PathBuf>,
}

/// Compiles the translations of the crate, and lists the locales with theirs in
/// `translations.rs`, for `include!`: `TRANSLATIONS`, and `SOURCE`, the place
/// there of the source text's.
pub fn compile_translations() -> Result<()> {
    let out = out_dir()?;
    let translations = hearth_linguist::compile(Path::new(""), &out)?;
    let source = translations
        .iter()
        .position(Translation::is_source)
        .ok_or("the source text has no translation file")?;
    let list: String = translations
        .iter()
        .map(|Translation { locale, file }| format!("({locale:?}, include_bytes!({file:?})),\n"))
        .collect();
    fs::write(
        out.join("translations.rs"),
        format!(
            "static TRANSLATIONS: &[(&str, &[u8])] = &[\n{list}];\nconst SOURCE: usize = {source};\n"
        ),
    )?;
    Ok(())
}

/// Removes the description of the types of the QML module `uri` that the last
/// build left.
///
/// cxx-qt-build 0.10 runs `qmlcachegen` before it writes this file. A first
/// build therefore compiles the QML without the module's types, and a later one
/// with those of the build before: the output differs, and `qmlcachegen` 6.12.1
/// crashes on the shell's CriticalBattery.qml.
pub fn forget_types_of_last_build(uri: &str) -> Result<()> {
    let module = out_dir()?
        .join("qt-build-utils/qml_modules")
        .join(uri.replace('.', "/"));
    match fs::remove_file(module.join("plugin.qmltypes")) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

fn out_dir() -> Result<PathBuf> {
    Ok(env::var("OUT_DIR")?.into())
}

/// Runs a build tool and returns its standard output.
fn run(command: &mut Command) -> Result<Vec<u8>> {
    let output = command
        .output()
        .map_err(|error| format!("cannot run {command:?}: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "{command:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(output.stdout)
}
