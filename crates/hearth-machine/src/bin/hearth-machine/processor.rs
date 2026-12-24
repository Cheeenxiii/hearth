//! The extensions of the processor.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use anyhow::Context as _;

/// What the kernel lists of them, in `/proc/cpuinfo` for `path`, for all processors alike.
pub fn extensions(path: &Path) -> anyhow::Result<BTreeSet<String>> {
    let text =
        fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    of(&text).with_context(|| format!("no extensions in {}", path.display()))
}

/// The line has another name on ARM. Processors that differ are not all of the same speed, but
/// the kernel lets a program use only what all of them have.
fn of(text: &str) -> Option<BTreeSet<String>> {
    let (_, extensions) = text
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| ["flags", "Features"].contains(&name.trim()))?;
    Some(
        extensions
            .split_ascii_whitespace()
            .map(str::to_owned)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extensions_are_read_on_each_architecture() {
        let names = |names: &[&str]| Some(names.iter().map(|&name| name.to_owned()).collect());
        let x86 = "processor\t: 0\nmodel name\t: A: B\nflags\t\t: fpu sse4_1 sse4_2\nbugs\t\t: x\n";
        assert_eq!(of(x86), names(&["fpu", "sse4_1", "sse4_2"]));
        let arm = "processor\t: 0\nFeatures\t: fp asimd\nCPU part\t: 0xd08\n";
        assert_eq!(of(arm), names(&["asimd", "fp"]));
        assert_eq!(of("processor\t: 0\n"), None);
    }
}
