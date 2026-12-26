//! Lists the controllers whose labels are known.

use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::path::PathBuf;

/// Lists for `src/labels.rs` the labels printed on the controllers that
/// `controller_list.h` of <https://github.com/libsdl-org/SDL> knows, as of
/// 3.4.22, by vendor and product.
fn main() -> Result<(), Box<dyn Error>> {
    const LIST: &str = "assets/sdl/controller_list.h";
    println!("cargo:rerun-if-changed={LIST}");
    let mut known = BTreeMap::new();
    for line in std::fs::read_to_string(LIST)?.lines() {
        if let Some(entry) = line.trim().strip_prefix("{ MAKE_CONTROLLER_ID") {
            let (id, kind) = controller(entry).ok_or_else(|| format!("cannot read {line}"))?;
            if let Some(labels) = labels(kind) {
                // The first one of a controller listed twice is the most precise.
                known.entry(id).or_insert(labels);
            }
        }
    }
    let list: String = known
        .iter()
        .map(|((vendor, product), labels)| {
            format!("(({vendor:#06x}, {product:#06x}), Labels::{labels}),\n")
        })
        .collect();
    std::fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("controllers.rs"),
        format!("static CONTROLLERS: &[((u16, u16), Labels)] = &[\n{list}];\n"),
    )?;
    Ok(())
}

/// Reads the vendor, the product and the type of
/// `( 0x045e, 0x028e ), k_eControllerType_XBox360Controller, …`.
fn controller(entry: &str) -> Option<((u16, u16), &str)> {
    let (id, entry) = entry.trim().strip_prefix('(')?.split_once(')')?;
    let (vendor, product) = id.split_once(',')?;
    let number = |text: &str| {
        let digits = text
            .trim()
            .trim_start_matches("0x")
            .trim_start_matches("0X");
        u16::from_str_radix(digits, 16).ok()
    };
    let kind = entry.trim_start_matches([',', ' ']);
    let kind = kind.strip_prefix("k_eControllerType_")?.split(',').next()?;
    Some(((number(vendor)?, number(product)?), kind))
}

/// `None` for a type that tells none.
fn labels(kind: &str) -> Option<&'static str> {
    if kind.contains("Switch") {
        Some("Nintendo")
    } else if ["PS3", "PS4", "PS5"].iter().any(|it| kind.contains(it)) {
        Some("PlayStation")
    } else if ["XBox", "Steam", "HoriSteam"]
        .iter()
        .any(|it| kind.starts_with(it))
    {
        Some("Xbox")
    } else {
        None
    }
}
