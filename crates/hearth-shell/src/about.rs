//! What Settings > System > About says of the console
//! (`docs/design/content.md`, "About").

use std::fs;

const OS_RELEASE: &str = "/etc/os-release";
const CPUINFO: &str = "/proc/cpuinfo";
const MEMINFO: &str = "/proc/meminfo";

/// None of what a file does not say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    /// The version of the system image.
    pub version: Option<String>,
    /// The processor's model name.
    pub processor: Option<String>,
    pub memory_gb: Option<u32>,
}

impl About {
    pub fn read() -> Self {
        let read = |path| fs::read_to_string(path).unwrap_or_default();
        Self {
            version: os_release("IMAGE_VERSION"),
            processor: value(&read(CPUINFO), "model name", ':').map(str::to_owned),
            memory_gb: value(&read(MEMINFO), "MemTotal", ':').and_then(marketed_gb),
        }
    }
}

/// A field of the running system's os-release, unless empty.
pub fn os_release(field: &str) -> Option<String> {
    let release = fs::read_to_string(OS_RELEASE).unwrap_or_default();
    value(&release, field, '=').map(|value| value.trim_matches('"').to_owned())
}

/// The value of the first line `<key><separator><value>`, unless empty.
fn value<'a>(text: &'a str, key: &str, separator: char) -> Option<&'a str> {
    text.lines()
        .filter_map(|line| line.split_once(separator))
        .find(|(name, _)| name.trim_end() == key)
        .map(|(_, value)| value.trim())
        .filter(|value| !value.is_empty())
}

/// The size memory is sold in: the kernel counts less, without what the
/// firmware and the graphics keep. Sizes are powers of two, or one and a half
/// times one.
fn marketed_gb(total: &str) -> Option<u32> {
    let kib: u64 = total.strip_suffix("kB")?.trim_end().parse().ok()?;
    let gib = u32::try_from(kib.div_ceil(1024 * 1024)).ok()?;
    let power = gib.checked_next_power_of_two()?;
    let between = power / 4 * 3;
    Some(if gib <= between { between } else { power })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_first_value_of_a_key() {
        let cpuinfo = "processor\t: 0\nmodel\t\t: 145\nmodel name\t: AMD Custom APU 0405\nmodel name\t: other\n";
        assert_eq!(
            value(cpuinfo, "model name", ':'),
            Some("AMD Custom APU 0405")
        );
        assert_eq!(value("IMAGE_VERSION=\n", "IMAGE_VERSION", '='), None);
        assert_eq!(value("", "MemTotal", ':'), None);
    }

    #[test]
    fn memory_is_given_as_sold() {
        for (total, gb) in [
            ("15211732 kB", Some(16)),
            ("16777216 kB", Some(16)),
            ("11812345 kB", Some(12)),
            ("24400000 kB", Some(24)),
            ("3900000 kB", Some(4)),
            ("1000000 kB", Some(1)),
            ("a lot", None),
        ] {
            assert_eq!(marketed_gb(total), gb, "{total}");
        }
    }
}
