//! What the kernel tells of a device that a HID driver runs, as most
//! controllers and keyboards are.

use std::fs;
use std::path::Path;

use tracing::warn;

/// `HID_ID` starts with the bus: this one is Bluetooth's, in hexadecimal.
const BLUETOOTH_BUS: &str = "0005";

/// The link of a HID device to the console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    Bluetooth {
        /// In lower case.
        address: Option<String>,
    },
    Other,
}

impl Link {
    /// The link of the device at `syspath`. One that is gone, or that no HID
    /// driver runs, is not known to be a Bluetooth one.
    pub fn of(syspath: &Path) -> Self {
        let link = fs::read_to_string(syspath.join("uevent"))
            .map_or(Self::Other, |uevent| Self::from_uevent(&uevent));
        if link == (Self::Bluetooth { address: None }) {
            warn!(?syspath, "a Bluetooth device without an address");
        }
        link
    }

    fn from_uevent(uevent: &str) -> Self {
        let value = |key: &str| {
            uevent
                .lines()
                .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
                .filter(|value| !value.is_empty())
        };
        let bus = value("HID_ID").and_then(|id| id.split(':').next());
        if bus == Some(BLUETOOTH_BUS) {
            Self::Bluetooth {
                address: value("HID_UNIQ").map(str::to_lowercase),
            }
        } else {
            Self::Other
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bluetooth_device_gives_its_address() {
        let uevent = "DRIVER=microsoft\nHID_ID=0005:0000045E:00000B13\n\
                      HID_NAME=Xbox Wireless Controller\nHID_PHYS=00:11:22:33:44:55\n\
                      HID_UNIQ=AA:bb:CC:dd:EE:ff\n";
        assert_eq!(
            Link::from_uevent(uevent),
            Link::Bluetooth {
                address: Some("aa:bb:cc:dd:ee:ff".into())
            }
        );
        assert_eq!(
            Link::from_uevent("HID_ID=0005:0000045E:00000B13\nHID_UNIQ=\n"),
            Link::Bluetooth { address: None }
        );
    }

    #[test]
    fn any_other_device_is_not_a_bluetooth_one() {
        for uevent in ["HID_ID=0003:0000045E:00000B12\n", "DRIVER=atkbd\n", ""] {
            assert_eq!(Link::from_uevent(uevent), Link::Other);
        }
        assert_eq!(Link::of(Path::new("/nowhere")), Link::Other);
    }
}
