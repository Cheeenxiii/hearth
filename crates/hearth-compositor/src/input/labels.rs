//! The labels printed on a controller's face buttons (ADR 0012).
//!
//! The image's udev hwdb entries set `HEARTH_BUTTON_LABELS` on the devices
//! of controllers whose labels are known. A composite device of InputPlumber
//! takes the value of the first of its source devices, or of their parents,
//! that carries the property.

use std::ffi::OsStr;
use std::path::Path;

use smithay::reexports::udev;

use crate::input::ButtonLabels;

/// The udev property naming a controller's labels.
const PROPERTY: &str = "HEARTH_BUTTON_LABELS";

impl ButtonLabels {
    /// The labels a value of `HEARTH_BUTTON_LABELS` names; any value other
    /// than `xbox`, `playstation` or `nintendo` means position glyphs.
    fn from_property(value: &OsStr) -> ButtonLabels {
        match value.as_encoded_bytes() {
            b"xbox" => ButtonLabels::Xbox,
            b"playstation" => ButtonLabels::PlayStation,
            b"nintendo" => ButtonLabels::Nintendo,
            _ => ButtonLabels::Position,
        }
    }
}

/// The labels named by the first of `devices` for which `property` returns
/// a value, or position glyphs if none does. `devices` lists each source
/// device followed by its parents.
fn first_labels<D>(
    devices: impl IntoIterator<Item = D>,
    property: impl Fn(&D) -> Option<&OsStr>,
) -> ButtonLabels {
    devices
        .into_iter()
        .find_map(|device| property(&device).map(ButtonLabels::from_property))
        .unwrap_or(ButtonLabels::Position)
}

/// The labels of a composite device whose source device nodes are `paths`
/// (InputPlumber's `SourceDevicePaths`), looked up in udev. Paths that do
/// not name an input or hidraw node known to udev are skipped.
pub fn lookup(paths: &[String]) -> ButtonLabels {
    let devices = paths
        .iter()
        .filter_map(|path| udev_device(path))
        .flat_map(|device| std::iter::successors(Some(device), udev::Device::parent));
    first_labels(devices, |device| device.property_value(PROPERTY))
}

/// The udev device of the node at `path`, found by its subsystem and name
/// rather than by the node itself, which InputPlumber may have moved.
fn udev_device(path: &str) -> Option<udev::Device> {
    let (subsystem, sysname) = subsystem_sysname(path)?;
    udev::Device::from_subsystem_sysname(subsystem.to_owned(), sysname.to_owned())
        .inspect_err(|error| tracing::debug!(path, %error, "no udev device for a controller node"))
        .ok()
}

/// The udev subsystem and device name of the node at `path`: `input` for
/// `eventN` and `jsN`, `hidraw` for `hidrawN`.
fn subsystem_sysname(path: &str) -> Option<(&'static str, &str)> {
    let name = Path::new(path).file_name()?.to_str()?;
    let numbered = |prefix: &str| {
        name.strip_prefix(prefix)
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    if numbered("event") || numbered("js") {
        Some(("input", name))
    } else if numbered("hidraw") {
        Some(("hidraw", name))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A device as the lookup sees it: the value of the property, if set.
    fn labels_of(devices: &[Option<&str>]) -> ButtonLabels {
        first_labels(devices.iter(), |device| device.map(OsStr::new))
    }

    #[test]
    fn known_values_name_their_labels() {
        assert_eq!(labels_of(&[Some("xbox")]), ButtonLabels::Xbox);
        assert_eq!(labels_of(&[Some("playstation")]), ButtonLabels::PlayStation);
        assert_eq!(labels_of(&[Some("nintendo")]), ButtonLabels::Nintendo);
        assert_eq!(labels_of(&[Some("position")]), ButtonLabels::Position);
    }

    #[test]
    fn missing_or_unknown_values_mean_position_glyphs() {
        assert_eq!(labels_of(&[]), ButtonLabels::Position);
        assert_eq!(labels_of(&[None, None]), ButtonLabels::Position);
        for value in ["", "Xbox", "sega", "xbox "] {
            assert_eq!(
                labels_of(&[Some(value)]),
                ButtonLabels::Position,
                "{value:?}"
            );
        }
    }

    #[test]
    fn the_first_device_carrying_the_property_decides() {
        assert_eq!(
            labels_of(&[None, Some("nintendo"), Some("xbox")]),
            ButtonLabels::Nintendo
        );
        assert_eq!(
            labels_of(&[Some("sega"), Some("xbox")]),
            ButtonLabels::Position
        );
    }

    #[test]
    fn nodes_are_found_by_subsystem_and_name() {
        assert_eq!(
            subsystem_sysname("/dev/input/event12"),
            Some(("input", "event12"))
        );
        assert_eq!(subsystem_sysname("/dev/input/js0"), Some(("input", "js0")));
        assert_eq!(
            subsystem_sysname("/dev/hidraw3"),
            Some(("hidraw", "hidraw3"))
        );
        assert_eq!(
            subsystem_sysname("/dev/inputplumber/sources/event4"),
            Some(("input", "event4"))
        );
    }

    #[test]
    fn other_paths_name_no_node() {
        for path in [
            "",
            "/",
            "/dev/input/event",
            "/dev/input/mouse0",
            "/dev/input/eventX",
            "/dev/hidraw",
            "/sys/bus/iio/devices/iio:device0",
        ] {
            assert_eq!(subsystem_sysname(path), None, "{path:?}");
        }
    }
}
