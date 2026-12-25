//! Installers of Windows games, and what they leave.

use std::fs;
use std::path::Path;

use crate::TestResult;
use crate::program::program;

/// A program whose manifest names `tool`, which made it, as small as Windows allows.
pub fn made_with(tool: &str) -> Vec<u8> {
    const OPTIONAL: usize = 0x58;
    const SECTION: usize = OPTIONAL + 0xe0;
    const RESOURCES: usize = 0x200;
    const ADDRESS: u32 = 0x1000;
    const MANIFEST: usize = 0x58;
    let manifest = format!(r#"<assembly><assemblyIdentity name="{tool}"/></assembly>"#);
    let size = u32::try_from(MANIFEST + manifest.len()).unwrap_or(0);
    let mut bytes = program(RESOURCES);
    let mut put = |at: usize, values: &[u32]| {
        for (index, value) in values.iter().enumerate() {
            let at = at + 4 * index;
            bytes.resize(bytes.len().max(at + 4), 0);
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
    };
    let resources = u32::try_from(RESOURCES).unwrap_or(0);
    put(0x44, &[0x0001_014c]);
    put(0x54, &[0xe0]);
    put(OPTIONAL, &[0x10b]);
    put(OPTIONAL + 112, &[ADDRESS, size]);
    put(SECTION + 8, &[size, ADDRESS, size, resources]);
    // Each directory has one entry, of an id: the manifests, their names, their languages.
    let directory = 1 << 31;
    put(RESOURCES + 0x0c, &[1 << 16, 24, directory | 0x18]);
    put(RESOURCES + 0x18 + 0x0c, &[1 << 16, 1, directory | 0x30]);
    put(RESOURCES + 0x30 + 0x0c, &[1 << 16, 1033, 0x48]);
    let length = u32::try_from(manifest.len()).unwrap_or(0);
    put(RESOURCES + 0x48, &[ADDRESS + 0x58, length, 0, 0]);
    bytes.extend_from_slice(manifest.as_bytes());
    bytes
}

pub fn inno_setup() -> Vec<u8> {
    made_with("JR.Inno.Setup")
}

pub fn nsis() -> Vec<u8> {
    made_with("Nullsoft.NSIS.exehead")
}

pub fn write_in(dir: &Path, files: &[(&str, &[u8])]) -> TestResult {
    for (path, bytes) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().ok_or("no parent")?)?;
        fs::write(path, bytes)?;
    }
    Ok(())
}

/// A shortcut to `program` in `folder`, as Proton notes it.
pub fn shortcut(name: &str, folder: &str, program: &str) -> String {
    format!(
        "[Desktop Entry]\nName={name}\nType=Application\n\
         Path=/tmp/hearth-pc/pfx/drive_c/{folder}\nStartupWMClass={program}\n"
    )
}
