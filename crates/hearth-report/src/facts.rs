//! What the kernel says of the machine. What it does not say is left out, and nothing here
//! fails: a report with a gap is worth more than none.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// The longest name that a report takes from a machine.
const LABEL_LENGTH: usize = 40;

/// The kinds of devices whose names tell that a driver made what Hearth uses.
const CLASSES: [&str; 8] = [
    "backlight",
    "bluetooth",
    "drm",
    "ieee80211",
    "leds",
    "net",
    "power_supply",
    "sound",
];

#[derive(Serialize)]
pub struct Facts {
    pub system: System,
    pub machine: Machine,
    /// The names of the devices of each class that has some.
    classes: BTreeMap<&'static str, Vec<String>>,
    displays: Vec<Display>,
    inputs: Vec<Input>,
    /// What needs a driver, the ones that have none first.
    devices: Vec<Device>,
}

#[derive(Serialize)]
pub struct System {
    version: Option<String>,
    kernel: Option<String>,
    architecture: &'static str,
}

#[derive(Default, Serialize)]
pub struct Machine {
    vendor: Option<String>,
    product: Option<String>,
    product_version: Option<String>,
    board: Option<String>,
    firmware: Option<String>,
    /// The model that the device tree names, on a machine that has one.
    model: Option<String>,
    /// From the most precise name to the most general.
    compatible: Vec<String>,
    processor: Option<String>,
    processors: usize,
    memory_mib: Option<u64>,
}

/// A connector of a graphics card.
#[derive(Serialize)]
struct Display {
    connector: String,
    connected: bool,
    enabled: bool,
    /// The one the display prefers first.
    modes: Vec<String>,
    /// Its own description, in hexadecimal.
    edid: Option<String>,
}

#[derive(Serialize)]
struct Input {
    name: Option<String>,
    /// Bus, vendor, product and version.
    id: String,
    /// The events it can send, as the kernel writes them.
    capabilities: BTreeMap<&'static str, String>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct Device {
    #[serde(skip_serializing_if = "Option::is_none")]
    driver: Option<String>,
    bus: String,
    name: String,
    /// By which the kernel looks for a driver.
    alias: String,
}

impl Facts {
    /// Reads the facts of the machine whose files are below `root`.
    pub fn read(root: &Path) -> Self {
        let sys = root.join("sys");
        Self {
            system: System::read(root),
            machine: Machine::read(root),
            classes: CLASSES
                .into_iter()
                .map(|class| (class, names(&sys.join("class").join(class))))
                .filter(|(_, names)| !names.is_empty())
                .collect(),
            displays: displays(&sys),
            inputs: inputs(&sys),
            devices: devices(&sys),
        }
    }
}

impl System {
    fn read(root: &Path) -> Self {
        let release = text(&root.join("usr/lib/os-release")).unwrap_or_default();
        Self {
            version: release
                .lines()
                .find_map(|line| line.strip_prefix("IMAGE_VERSION="))
                .map(|version| version.trim_matches('"').to_owned()),
            kernel: text(&root.join("proc/sys/kernel/osrelease")),
            architecture: std::env::consts::ARCH,
        }
    }
}

impl Machine {
    fn read(root: &Path) -> Self {
        let dmi = |name: &str| text(&root.join("sys/class/dmi/id").join(name));
        let tree = |name: &str| {
            let strings = text(&root.join("sys/firmware/devicetree/base").join(name));
            let strings = strings.unwrap_or_default();
            let strings = strings.split('\0').filter(|string| !string.is_empty());
            strings.map(str::to_owned).collect::<Vec<_>>()
        };
        let processors = text(&root.join("proc/cpuinfo")).unwrap_or_default();
        let field = |text: &str, name: &str| {
            text.lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(field, _)| field.trim() == name)
                .map(|(_, value)| value.trim().to_owned())
        };
        let memory = text(&root.join("proc/meminfo")).unwrap_or_default();
        Self {
            vendor: dmi("sys_vendor"),
            product: dmi("product_name"),
            product_version: dmi("product_version"),
            board: dmi("board_name"),
            firmware: dmi("bios_version"),
            model: tree("model").into_iter().next(),
            compatible: tree("compatible"),
            processor: field(&processors, "model name"),
            processors: processors
                .lines()
                .filter(|line| line.starts_with("processor"))
                .count(),
            memory_mib: field(&memory, "MemTotal")
                .and_then(|size| size.split(' ').next()?.parse::<u64>().ok())
                .map(|kib| kib / 1024),
        }
    }

    /// A name for the files of this machine, of letters, digits and dashes.
    pub fn label(&self) -> String {
        let name = self.model.as_ref().or(self.product.as_ref());
        let words = name.map(String::as_str).unwrap_or_default();
        let words = words
            .split(|character: char| !character.is_ascii_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let label = words[..words.len().min(LABEL_LENGTH)].to_ascii_lowercase();
        match label.trim_end_matches('-') {
            "" => "unknown".to_owned(),
            label => label.to_owned(),
        }
    }
}

fn displays(sys: &Path) -> Vec<Display> {
    entries(&sys.join("class/drm"))
        .into_iter()
        .filter_map(|connector| {
            let file = |name: &str| text(&connector.join(name));
            let edid = fs::read(connector.join("edid")).unwrap_or_default();
            Some(Display {
                connected: file("status")? == "connected",
                connector: name(&connector),
                enabled: file("enabled").is_some_and(|state| state == "enabled"),
                modes: file("modes")
                    .map(|modes| modes.lines().map(str::to_owned).collect())
                    .unwrap_or_default(),
                edid: (!edid.is_empty())
                    .then(|| edid.iter().map(|byte| format!("{byte:02x}")).collect()),
            })
        })
        .collect()
}

fn inputs(sys: &Path) -> Vec<Input> {
    entries(&sys.join("class/input"))
        .into_iter()
        .filter_map(|input| {
            let id = ["bustype", "vendor", "product", "version"]
                .map(|field| text(&input.join("id").join(field)));
            let [Some(bus), Some(vendor), Some(product), Some(version)] = id else {
                return None;
            };
            Some(Input {
                name: text(&input.join("name")),
                id: format!("{bus}:{vendor}:{product}:{version}"),
                capabilities: ["abs", "ev", "ff", "key", "sw"]
                    .into_iter()
                    .filter_map(|kind| Some((kind, text(&input.join("capabilities").join(kind))?)))
                    .filter(|(_, events)| events != "0")
                    .collect(),
            })
        })
        .collect()
}

fn devices(sys: &Path) -> Vec<Device> {
    let mut devices = Vec::new();
    for bus in entries(&sys.join("bus")) {
        // ACPI describes devices that another bus holds too, and most have no driver there.
        if name(&bus) == "acpi" {
            continue;
        }
        for device in entries(&bus.join("devices")) {
            let Some(alias) = text(&device.join("modalias")) else {
                continue;
            };
            devices.push(Device {
                driver: fs::read_link(device.join("driver"))
                    .ok()
                    .map(|driver| name(&driver)),
                bus: name(&bus),
                name: name(&device),
                alias,
            });
        }
    }
    devices.sort();
    devices
}

/// The paths in a directory, in the order of their names.
fn entries(directory: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(directory).into_iter().flatten().flatten();
    let mut entries: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
    entries.sort();
    entries
}

fn names(directory: &Path) -> Vec<String> {
    entries(directory).iter().map(|path| name(path)).collect()
}

fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// The text of a file that is there and says something.
fn text(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::os::unix::fs::symlink;

    use super::*;

    fn machine(files: &[(&str, &str)]) -> io::Result<tempfile::TempDir> {
        let root = tempfile::tempdir()?;
        for (path, content) in files {
            let path = root.path().join(path);
            fs::create_dir_all(path.with_file_name(""))?;
            fs::write(path, content)?;
        }
        Ok(root)
    }

    #[test]
    fn a_machine_that_says_nothing_gives_an_empty_report() -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        let facts = Facts::read(root.path());
        assert_eq!(facts.machine.label(), "unknown");
        toml::to_string(&facts)?;
        Ok(())
    }

    #[test]
    fn a_pc_is_named_by_its_firmware_and_a_board_by_its_device_tree() -> io::Result<()> {
        let pc = machine(&[
            ("sys/class/dmi/id/sys_vendor", "Valve\n"),
            ("sys/class/dmi/id/product_name", "Jupiter\n"),
            (
                "proc/cpuinfo",
                "processor\t: 0\nmodel name\t: AMD\n\nprocessor\t: 1\n",
            ),
            (
                "proc/meminfo",
                "MemTotal:       2048000 kB\nMemFree: 1 kB\n",
            ),
        ])?;
        let pc = Machine::read(pc.path());
        assert_eq!(pc.label(), "jupiter");
        assert_eq!(pc.vendor.as_deref(), Some("Valve"));
        assert_eq!(pc.processor.as_deref(), Some("AMD"));
        assert_eq!((pc.processors, pc.memory_mib), (2, Some(2000)));

        let board = machine(&[
            (
                "sys/firmware/devicetree/base/model",
                "Raspberry Pi 4 Model B Rev 1.4\0",
            ),
            (
                "sys/firmware/devicetree/base/compatible",
                "raspberrypi,4-model-b\0brcm,bcm2711\0",
            ),
        ])?;
        let board = Machine::read(board.path());
        assert_eq!(board.label(), "raspberry-pi-4-model-b-rev-1-4");
        assert_eq!(board.compatible, ["raspberrypi,4-model-b", "brcm,bcm2711"]);
        Ok(())
    }

    #[test]
    fn a_label_is_a_short_name_of_plain_characters() {
        let label = |product: &str| {
            let product = Some(product.to_owned());
            Machine {
                product,
                ..Machine::default()
            }
            .label()
        };
        assert_eq!(label("../Größe: \"9\""), "gr-e-9");
        assert_eq!(label(&"abc ".repeat(20)).len(), 39);
    }

    #[test]
    fn devices_without_a_driver_come_first() -> io::Result<()> {
        let root = machine(&[
            ("sys/bus/pci/devices/0000:00:01.0/modalias", "pci:v1\n"),
            ("sys/bus/usb/devices/1-1:1.0/modalias", "usb:v2\n"),
            ("sys/bus/usb/devices/usb1/bNumConfigurations", "1\n"),
            (
                "sys/bus/acpi/devices/PNP0C09:00/modalias",
                "acpi:PNP0C09:\n",
            ),
        ])?;
        let sys = root.path().join("sys");
        symlink(
            "../../../../bus/pci/drivers/virtio-pci",
            sys.join("bus/pci/devices/0000:00:01.0/driver"),
        )?;
        let devices = devices(&sys);
        let found: Vec<_> = devices
            .iter()
            .map(|device| (device.name.as_str(), device.driver.as_deref()))
            .collect();
        assert_eq!(
            found,
            [("1-1:1.0", None), ("0000:00:01.0", Some("virtio-pci"))]
        );
        Ok(())
    }

    #[test]
    fn a_display_comes_with_its_modes_and_its_description() -> io::Result<()> {
        let root = machine(&[
            ("sys/class/drm/version", "drm 1.1.0\n"),
            ("sys/class/drm/card0/uevent", "MAJOR=226\n"),
            ("sys/class/drm/card0-eDP-1/status", "connected\n"),
            ("sys/class/drm/card0-eDP-1/enabled", "enabled\n"),
            ("sys/class/drm/card0-eDP-1/modes", "800x1280\n640x480\n"),
            ("sys/class/drm/card0-eDP-1/edid", "\0A"),
        ])?;
        let displays = displays(&root.path().join("sys"));
        let [panel] = displays.as_slice() else {
            return Err(io::Error::other("one display"));
        };
        assert!(panel.connected && panel.enabled);
        assert_eq!(panel.connector, "card0-eDP-1");
        assert_eq!(panel.modes, ["800x1280", "640x480"]);
        assert_eq!(panel.edid.as_deref(), Some("0041"));
        Ok(())
    }

    #[test]
    fn an_input_comes_with_what_it_can_send() -> io::Result<()> {
        let input = "sys/class/input/input3";
        let files = [
            ("id/bustype", "0003\n"),
            ("id/vendor", "045e\n"),
            ("id/product", "028e\n"),
            ("id/version", "0110\n"),
            ("name", "Gamepad\n"),
            ("capabilities/ev", "20000b\n"),
            ("capabilities/sw", "0\n"),
        ]
        .map(|(file, content)| (format!("{input}/{file}"), content));
        let files: Vec<_> = files
            .iter()
            .map(|(path, text)| (path.as_str(), *text))
            .collect();
        let root = machine(&files)?;
        let inputs = inputs(&root.path().join("sys"));
        let [gamepad] = inputs.as_slice() else {
            return Err(io::Error::other("one input"));
        };
        assert_eq!(gamepad.id, "0003:045e:028e:0110");
        assert_eq!(
            gamepad.capabilities,
            BTreeMap::from([("ev", "20000b".to_owned())])
        );
        Ok(())
    }
}
