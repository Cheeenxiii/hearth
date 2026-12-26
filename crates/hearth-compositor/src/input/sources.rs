//! What udev knows of a controller through the source devices of its
//! InputPlumber composite device (ADR 0012, 0023).
//!
//! The image's udev hwdb entries set `HEARTH_BUTTON_LABELS` on the devices
//! of controllers whose labels are known. A composite device takes the value
//! of the first of its source devices, or of their parents, that carries the
//! property. Its name, connection and driver device are those of its first
//! source. The connection follows the bus the kernel reports for that source:
//! the `id/bustype` attribute of its input device, or the bus of the
//! `HID_ID` of its HID device. A controller that a program created has no
//! driver device: its input device stands for it.

use std::ffi::OsStr;
use std::path::Path;

use smithay::reexports::udev;

use crate::input::ButtonLabels;
use crate::input::controllers::ConnectionType;

/// The udev property naming a controller's labels.
const LABELS_PROPERTY: &str = "HEARTH_BUTTON_LABELS";
/// The udev property holding a HID device's name.
const HID_NAME_PROPERTY: &str = "HID_NAME";
/// The udev property of a HID device that starts with its bus, as the
/// kernel numbers buses, in hexadecimal.
const HID_ID_PROPERTY: &str = "HID_ID";
/// The attribute of an input device that holds its bus, in hexadecimal.
const INPUT_BUS_ATTRIBUTE: &str = "id/bustype";

/// The buses of `include/uapi/linux/input.h` that tell where a controller
/// is attached.
const BUS_USB: u16 = 0x03;
const BUS_BLUETOOTH: u16 = 0x05;
/// The buses a console's own controls sit on: no connector leads to them.
const BUILT_IN_BUSES: [u16; 7] = [
    0x11, // i8042, the keyboard controller
    0x18, // I2C
    0x19, // host
    0x1c, // SPI
    0x1d, // RMI
    0x1f, // Intel ISH
    0x20, // AMD sensor fusion hub
];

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

/// The udev property of a device that has the keys to type with, and not
/// only a few, as a power button.
const KEYBOARD_PROPERTY: &str = "ID_INPUT_KEYBOARD";
/// Where the kernel puts the input devices that programs create.
const CREATED_BY_PROGRAMS: &str = "/sys/devices/virtual/input";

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

/// Whether `device` has the keys to type with, and is not one that a program
/// creates.
pub fn is_keyboard(device: &udev::Device) -> bool {
    is_typed_on(device)
}

fn is_typed_on(device: &impl Node) -> bool {
    device.property(KEYBOARD_PROPERTY) == Some(OsStr::new("1"))
        && !device.syspath().starts_with(CREATED_BY_PROGRAMS)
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
        .map(chain)
        .collect();
    describe(&chains)
}

/// The sysfs path of the device the driver of the input device `device` is
/// bound to.
pub fn driver_of(device: udev::Device) -> String {
    driver_device(&chain(device))
}

/// A device, then its parents.
fn chain(device: udev::Device) -> Vec<udev::Device> {
    std::iter::successors(Some(device), udev::Device::parent).collect()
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
/// subsystems, the device the kernel driver is bound to; or of the input device
/// that a program created, which no driver is.
fn driver_device<N: Node>(chain: &[N]) -> String {
    let created = chain
        .last()
        .filter(|node| node.syspath().parent() == Some(Path::new(CREATED_BY_PROGRAMS)));
    chain
        .iter()
        .find(|node| !is_subsystem(*node, INPUT) && !is_subsystem(*node, HIDRAW))
        .or(created)
        .map(|node| node.syspath().to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Reads a bus number written in hexadecimal.
fn hexadecimal(value: &OsStr) -> Option<u16> {
    u16::from_str_radix(value.to_str()?.trim(), 16).ok()
}

/// The bus a source device is attached to: that of its input device, or
/// the one a HID device's `HID_ID` starts with, which also covers hidraw
/// nodes and devices created through uhid, such as Bluetooth ones.
fn bus<N: Node>(chain: &[N]) -> Option<u16> {
    chain.iter().find_map(|node| {
        node.attribute(INPUT_BUS_ATTRIBUTE)
            .and_then(hexadecimal)
            .or_else(|| {
                let hid_id = node.property(HID_ID_PROPERTY)?.to_str()?;
                hexadecimal(OsStr::new(hid_id.split(':').next()?))
            })
    })
}

/// How a source device is connected: by Bluetooth or USB, built into the
/// console when it sits on one of its internal buses or on a fixed USB
/// device, and unknown when no bus is found.
fn connection<N: Node>(chain: &[N]) -> ConnectionType {
    match bus(chain) {
        Some(BUS_BLUETOOTH) => ConnectionType::Bluetooth,
        Some(BUS_USB) => {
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
        Some(bus) if BUILT_IN_BUSES.contains(&bus) => ConnectionType::BuiltIn,
        _ => ConnectionType::Unknown,
    }
}

/// The udev device of the node at `path`, found by its subsystem and name
/// rather than by the node itself, which InputPlumber may have moved.
pub fn udev_device(path: &str) -> Option<udev::Device> {
    let (subsystem, sysname) = subsystem_sysname(path)?;
    udev::Device::from_subsystem_sysname(subsystem.to_owned(), sysname.to_owned())
        .inspect_err(|error| tracing::debug!(path, %error, "no udev device for an input node"))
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

    #[test]
    fn a_keyboard_has_the_keys_to_type_with_and_is_not_made_by_a_program() {
        const USB: &str = "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-1/1-1:1.0/input/input7";
        const UINPUT: &str = "/sys/devices/virtual/input/input8";
        // One that BlueZ hands to the kernel.
        const UHID: &str = "/sys/devices/virtual/misc/uhid/0005:046D:B342.0001/input/input9";
        for (syspath, property, expected) in [
            (USB, KEYBOARD_PROPERTY, true),
            (UHID, KEYBOARD_PROPERTY, true),
            (USB, "ID_INPUT_KEY", false),
            (UINPUT, KEYBOARD_PROPERTY, false),
        ] {
            let device = TestNode::new("input", syspath).property(property, "1");
            assert_eq!(is_typed_on(&device), expected, "{syspath} {property}");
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
            TestNode::new("input", "/sys/test/input5/event7"),
            TestNode::new("input", "/sys/test/input5")
                .attribute("id/bustype", "0003\n")
                .attribute("name", "Pad One\n"),
            TestNode::new("hid", "/sys/test/0003:045E:028E.0001")
                .property("HID_ID", "0003:0000045E:0000028E"),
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
            TestNode::new("hidraw", "/sys/first/hidraw0"),
            TestNode::new("hid", "/sys/first/hid")
                .property("HID_ID", "0005:0000054C:00000CE6")
                .property("HID_NAME", "First"),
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
        let created = vec![
            TestNode::new("input", "/sys/devices/virtual/input/input9/event4"),
            TestNode::new("input", "/sys/devices/virtual/input/input9"),
        ];
        assert_eq!(
            describe(&[created]).syspath,
            "/sys/devices/virtual/input/input9"
        );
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

    /// The chain of a Bluetooth controller that BlueZ exposes through uhid:
    /// an input device, and the HID device of the virtual bus.
    fn uhid_bluetooth_input_chain() -> Vec<TestNode> {
        vec![
            TestNode::new(
                "input",
                "/sys/devices/virtual/misc/uhid/0005:057E:2009.0003/input/input9/event12",
            ),
            TestNode::new(
                "input",
                "/sys/devices/virtual/misc/uhid/0005:057E:2009.0003/input/input9",
            )
            .attribute("id/bustype", "0005\n")
            .attribute("name", "Pad Three"),
            TestNode::new("hid", "/sys/devices/virtual/misc/uhid/0005:057E:2009.0003")
                .property("HID_ID", "0005:0000057E:00002009"),
            TestNode::new("misc", "/sys/devices/virtual/misc/uhid"),
        ]
    }

    /// The chain of a hidraw node whose HID device sits on `hid_id`.
    fn hidraw_chain(hid_id: &'static str) -> Vec<TestNode> {
        vec![
            TestNode::new("hidraw", "/sys/test/hidraw4"),
            TestNode::new("hid", "/sys/test/hid").property("HID_ID", hid_id),
        ]
    }

    #[test]
    fn a_uhid_controller_on_the_bluetooth_bus_is_bluetooth() {
        let facts = describe(&[uhid_bluetooth_input_chain()]);
        assert_eq!(facts.connection, ConnectionType::Bluetooth);
        assert_eq!(
            facts.syspath,
            "/sys/devices/virtual/misc/uhid/0005:057E:2009.0003"
        );
    }

    #[test]
    fn the_bus_of_a_hidraw_source_is_the_first_field_of_hid_id() {
        let bluetooth = hidraw_chain("0005:0000054C:00000CE6");
        assert_eq!(describe(&[bluetooth]).connection, ConnectionType::Bluetooth);
        let mut usb = hidraw_chain("0003:0000054C:00000CE6");
        usb.push(TestNode::new("usb", "/sys/test/1-2").attribute("removable", "removable"));
        assert_eq!(describe(&[usb]).connection, ConnectionType::Usb);
        let mut fixed = hidraw_chain("0003:000028DE:00001205");
        fixed.push(TestNode::new("usb", "/sys/test/3-3").attribute("removable", "fixed"));
        assert_eq!(describe(&[fixed]).connection, ConnectionType::BuiltIn);
    }

    #[test]
    fn a_controller_on_an_internal_bus_is_built_in() {
        for bus in ["0011", "0018", "0019", "001c", "001d", "001f", "0020"] {
            let input =
                vec![TestNode::new("input", "/sys/test/input0").attribute("id/bustype", bus)];
            assert_eq!(
                describe(&[input]).connection,
                ConnectionType::BuiltIn,
                "{bus}"
            );
        }
        let i2c = hidraw_chain("0018:000006CB:00007F8F");
        assert_eq!(describe(&[i2c]).connection, ConnectionType::BuiltIn);
    }

    #[test]
    fn a_source_without_a_known_bus_has_an_unknown_connection() {
        let none = vec![TestNode::new("input", "/sys/test/event0")];
        assert_eq!(describe(&[none]).connection, ConnectionType::Unknown);
        let virtual_bus =
            vec![TestNode::new("input", "/sys/test/input0").attribute("id/bustype", "0006")];
        assert_eq!(describe(&[virtual_bus]).connection, ConnectionType::Unknown);
        let unreadable =
            vec![TestNode::new("input", "/sys/test/input0").attribute("id/bustype", "usb")];
        assert_eq!(describe(&[unreadable]).connection, ConnectionType::Unknown);
        assert_eq!(
            describe(&[hidraw_chain("garbage")]).connection,
            ConnectionType::Unknown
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
