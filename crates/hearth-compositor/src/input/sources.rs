//! What udev knows of a controller through the source devices of its
//! InputPlumber composite device (ADR 0012, 0019).
//!
//! The image's udev hwdb entries set `HEARTH_BUTTON_LABELS` on the devices
//! of controllers whose labels are known. A composite device takes the value
//! of the first of its source devices, or of their parents, that carries the
//! property. Its name, connection and driver device are those of its first
//! source.

use std::ffi::OsStr;
use std::path::Path;

use smithay::reexports::udev;

use crate::input::ButtonLabels;
use crate::input::controllers::ConnectionType;

/// The udev property naming a controller's labels.
const LABELS_PROPERTY: &str = "HEARTH_BUTTON_LABELS";
/// The udev property naming the bus a device is attached to.
const BUS_PROPERTY: &str = "ID_BUS";
/// The udev property holding a HID device's name.
const HID_NAME_PROPERTY: &str = "HID_NAME";

const INPUT: &str = "input";
const HIDRAW: &str = "hidraw";
const USB: &str = "usb";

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

/// A device of a source device's chain, as the lookup reads it.
trait Node {
    fn subsystem(&self) -> Option<&OsStr>;
    fn syspath(&self) -> &Path;
    fn property(&self, name: &str) -> Option<&OsStr>;
    fn attribute(&self, name: &str) -> Option<&OsStr>;
}

impl Node for udev::Device {
    fn subsystem(&self) -> Option<&OsStr> {
        udev::Device::subsystem(self)
    }

    fn syspath(&self) -> &Path {
        udev::Device::syspath(self)
    }

    fn property(&self, name: &str) -> Option<&OsStr> {
        self.property_value(name)
    }

    fn attribute(&self, name: &str) -> Option<&OsStr> {
        self.attribute_value(name)
    }
}

fn is_subsystem(node: &impl Node, subsystem: &str) -> bool {
    node.subsystem() == Some(OsStr::new(subsystem))
}

/// What udev tells of a controller through its source devices.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Facts {
    pub labels: ButtonLabels,
    /// The name the first source device reports, if it reports one.
    pub name: Option<String>,
    pub connection: ConnectionType,
    /// The sysfs path of the device the first source's driver is bound to;
    /// empty when there is no source.
    pub syspath: String,
}

/// The facts about a composite device whose source device nodes are
/// `paths` (InputPlumber's `SourceDevicePaths`), looked up in udev. Paths
/// that do not name an input or hidraw node known to udev are skipped.
pub fn lookup(paths: &[String]) -> Facts {
    let chains: Vec<Vec<udev::Device>> = paths
        .iter()
        .filter_map(|path| udev_device(path))
        .map(|device| std::iter::successors(Some(device), udev::Device::parent).collect())
        .collect();
    describe(&chains)
}

/// The facts read from the chains of the source devices, each a device
/// followed by its parents. The first chain is the first source.
fn describe<N: Node>(chains: &[Vec<N>]) -> Facts {
    let labels = chains
        .iter()
        .flatten()
        .find_map(|node| node.property(LABELS_PROPERTY))
        .map_or(ButtonLabels::Position, ButtonLabels::from_property);
    let Some(source) = chains.first() else {
        return Facts {
            labels,
            name: None,
            connection: ConnectionType::Unknown,
            syspath: String::new(),
        };
    };
    Facts {
        labels,
        name: name(source),
        connection: connection(source),
        syspath: driver_device(source),
    }
}

/// The name of a source device: the `name` attribute of its input device,
/// or `HID_NAME` for a hidraw node.
fn name<N: Node>(chain: &[N]) -> Option<String> {
    let value = if chain.first().is_some_and(|node| is_subsystem(node, HIDRAW)) {
        chain
            .iter()
            .find_map(|node| node.property(HID_NAME_PROPERTY))
    } else {
        chain
            .iter()
            .filter(|node| is_subsystem(*node, INPUT))
            .find_map(|node| node.attribute("name"))
    };
    value
        .map(|value| value.to_string_lossy().trim().to_owned())
        .filter(|name| !name.is_empty())
}

/// The sysfs path of the nearest ancestor outside the `input` and `hidraw`
/// subsystems, the device the kernel driver is bound to.
fn driver_device<N: Node>(chain: &[N]) -> String {
    chain
        .iter()
        .find(|node| !is_subsystem(*node, INPUT) && !is_subsystem(*node, HIDRAW))
        .map(|node| node.syspath().to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// How a source device is connected: by Bluetooth or USB, or built into
/// the console when the bus is neither or the USB device is fixed.
fn connection<N: Node>(chain: &[N]) -> ConnectionType {
    let bus = chain.iter().find_map(|node| node.property(BUS_PROPERTY));
    match bus.map(OsStr::as_encoded_bytes) {
        Some(b"bluetooth") => ConnectionType::Bluetooth,
        Some(b"usb") => {
            let removable = chain
                .iter()
                .filter(|node| is_subsystem(*node, USB))
                .find_map(|node| node.attribute("removable"));
            if removable == Some(OsStr::new("fixed")) {
                ConnectionType::BuiltIn
            } else {
                ConnectionType::Usb
            }
        }
        _ => ConnectionType::BuiltIn,
    }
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

    /// A device of a chain, as the lookup sees it.
    #[derive(Default)]
    struct TestNode {
        subsystem: Option<&'static str>,
        syspath: &'static str,
        properties: Vec<(&'static str, &'static str)>,
        attributes: Vec<(&'static str, &'static str)>,
    }

    impl TestNode {
        fn new(subsystem: &'static str, syspath: &'static str) -> TestNode {
            TestNode {
                subsystem: Some(subsystem),
                syspath,
                ..TestNode::default()
            }
        }

        fn property(mut self, name: &'static str, value: &'static str) -> TestNode {
            self.properties.push((name, value));
            self
        }

        fn attribute(mut self, name: &'static str, value: &'static str) -> TestNode {
            self.attributes.push((name, value));
            self
        }
    }

    impl Node for TestNode {
        fn subsystem(&self) -> Option<&OsStr> {
            self.subsystem.map(OsStr::new)
        }

        fn syspath(&self) -> &Path {
            Path::new(self.syspath)
        }

        fn property(&self, name: &str) -> Option<&OsStr> {
            self.properties
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsStr::new(*value))
        }

        fn attribute(&self, name: &str) -> Option<&OsStr> {
            self.attributes
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsStr::new(*value))
        }
    }

    /// The labels of one source whose devices carry the given values of
    /// the property, if set.
    fn labels_of(devices: &[Option<&'static str>]) -> ButtonLabels {
        let chain: Vec<TestNode> = devices
            .iter()
            .map(|value| {
                let node = TestNode::new("input", "/sys/test");
                match value {
                    Some(value) => node.property(LABELS_PROPERTY, value),
                    None => node,
                }
            })
            .collect();
        describe(&[chain]).labels
    }

    const USB_DEVICE: &str = "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-2";

    /// The chain of an input source: its event node, input device, the HID
    /// device and the USB interface and device.
    fn usb_input_chain(removable: &'static str) -> Vec<TestNode> {
        vec![
            TestNode::new("input", "/sys/test/input5/event7").property("ID_BUS", "usb"),
            TestNode::new("input", "/sys/test/input5")
                .property("ID_BUS", "usb")
                .attribute("name", "Pad One\n"),
            TestNode::new("hid", "/sys/test/0003:045E:028E.0001"),
            TestNode::new("usb", "/sys/test/1-2:1.0"),
            TestNode::new("usb", USB_DEVICE).attribute("removable", removable),
        ]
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
    fn a_composite_device_without_sources_is_unknown() {
        let facts = describe::<TestNode>(&[]);
        assert_eq!(facts.name, None);
        assert_eq!(facts.connection, ConnectionType::Unknown);
        assert_eq!(facts.syspath, "");
    }

    #[test]
    fn an_input_source_is_named_by_its_input_device() {
        let facts = describe(&[usb_input_chain("removable")]);
        assert_eq!(facts.name.as_deref(), Some("Pad One"));
    }

    #[test]
    fn a_hidraw_source_is_named_by_hid_name() {
        let chain = vec![
            TestNode::new("hidraw", "/sys/test/hidraw3"),
            TestNode::new("hid", "/sys/test/0003:054C:0CE6.0002").property("HID_NAME", "Pad Two"),
        ];
        assert_eq!(describe(&[chain]).name.as_deref(), Some("Pad Two"));
    }

    #[test]
    fn the_first_source_decides_the_name_connection_and_device() {
        let hidraw = vec![
            TestNode::new("hidraw", "/sys/first/hidraw0").property("ID_BUS", "bluetooth"),
            TestNode::new("hid", "/sys/first/hid").property("HID_NAME", "First"),
            TestNode::new("bluetooth", "/sys/first/bt"),
        ];
        let facts = describe(&[hidraw, usb_input_chain("removable")]);
        assert_eq!(facts.name.as_deref(), Some("First"));
        assert_eq!(facts.connection, ConnectionType::Bluetooth);
        assert_eq!(facts.syspath, "/sys/first/hid");
    }

    #[test]
    fn the_device_is_the_nearest_ancestor_outside_input_and_hidraw() {
        assert_eq!(
            describe(&[usb_input_chain("removable")]).syspath,
            "/sys/test/0003:045E:028E.0001"
        );
        let all_input = vec![TestNode::new("input", "/sys/test/event0")];
        assert_eq!(describe(&[all_input]).syspath, "");
    }

    #[test]
    fn a_removable_usb_controller_is_usb() {
        assert_eq!(
            describe(&[usb_input_chain("removable")]).connection,
            ConnectionType::Usb
        );
        assert_eq!(
            describe(&[usb_input_chain("unknown")]).connection,
            ConnectionType::Usb
        );
    }

    #[test]
    fn a_fixed_usb_controller_is_built_in() {
        assert_eq!(
            describe(&[usb_input_chain("fixed")]).connection,
            ConnectionType::BuiltIn
        );
    }

    #[test]
    fn a_controller_on_another_bus_is_built_in() {
        let i2c = vec![TestNode::new("input", "/sys/test/event0").property("ID_BUS", "i2c")];
        assert_eq!(describe(&[i2c]).connection, ConnectionType::BuiltIn);
        let unknown = vec![TestNode::new("input", "/sys/test/event0")];
        assert_eq!(describe(&[unknown]).connection, ConnectionType::BuiltIn);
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
