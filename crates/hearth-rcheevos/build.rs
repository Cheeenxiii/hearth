//! Compiles `rcheevos`.

use std::{fs, io};

const DIRECTORIES: [&str; 4] = [
    "rcheevos/src",
    "rcheevos/src/rapi",
    "rcheevos/src/rcheevos",
    "rcheevos/src/rhash",
];

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=rcheevos");
    let mut build = cc::Build::new();
    build
        .include("rcheevos/include")
        .include("rcheevos/src")
        .define("RC_DISABLE_LUA", None)
        .warnings(false);
    for directory in DIRECTORIES {
        for entry in fs::read_dir(directory)? {
            let path = entry?.path();
            if path.extension() == Some("c".as_ref()) {
                build.file(path);
            }
        }
    }
    build.compile("rcheevos");
    Ok(())
}
