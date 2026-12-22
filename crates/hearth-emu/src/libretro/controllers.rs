//! The controllers of the emulated console: what the engine manifest connects
//! to each of its ports.

use std::collections::HashSet;
use std::ffi::c_uint;
use std::str::FromStr;

/// The controller connected for one player, in place of the core's default:
/// `--controller <player>=<libretro device id>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Controller {
    /// 0 for the first player.
    pub(super) port: c_uint,
    pub(super) device: c_uint,
}

impl Controller {
    /// The libretro `devices` of the console's ports, from the first.
    pub fn of_ports(devices: &[c_uint]) -> Vec<Controller> {
        (0..)
            .zip(devices)
            .map(|(port, &device)| Controller { port, device })
            .collect()
    }
}

impl FromStr for Controller {
    type Err = String;

    fn from_str(argument: &str) -> Result<Controller, String> {
        let (player, device) = argument
            .split_once('=')
            .ok_or("expected <player>=<libretro device id>")?;
        let port = player
            .parse::<c_uint>()
            .ok()
            .and_then(|player| player.checked_sub(1))
            .ok_or_else(|| format!("\"{player}\" is not a player: the first is 1"))?;
        let device = device
            .parse()
            .map_err(|_| format!("\"{device}\" is not a libretro device id"))?;
        Ok(Controller { port, device })
    }
}

/// The controllers a core supports, as it declares them: for each port, the
/// ids of its devices.
#[derive(Debug, Default)]
pub(super) struct Ports(pub Vec<HashSet<c_uint>>);

impl Ports {
    pub fn accept(&self, port: c_uint, device: c_uint) -> bool {
        usize::try_from(port)
            .ok()
            .and_then(|port| self.0.get(port))
            .is_some_and(|devices| devices.contains(&device))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_controller_is_a_player_and_a_device() {
        assert_eq!(
            "1=261".parse(),
            Ok(Controller {
                port: 0,
                device: 261
            })
        );
        for argument in ["", "1", "0=1", "=1", "1=", "one=1", "1=pad", "1=-1"] {
            assert!(argument.parse::<Controller>().is_err(), "{argument}");
        }
    }

    #[test]
    fn a_port_accepts_the_devices_the_core_declares_for_it() {
        let ports = Ports(vec![HashSet::from([1, 261]), HashSet::from([1])]);
        assert!(ports.accept(0, 261) && ports.accept(1, 1));
        assert!(!ports.accept(1, 261));
        assert!(!ports.accept(2, 1));
        assert!(!Ports::default().accept(0, 1));
    }
}
