//! A stand-in for UPower, limited to its display device.

use anyhow::Context;
use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;

use crate::SystemBus;

const BUS_NAME: &str = "org.freedesktop.UPower";
const DISPLAY_DEVICE: &str = "/org/freedesktop/UPower/devices/DisplayDevice";

/// What the display device tells, with the values of UPower's
/// `org.freedesktop.UPower.Device` interface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayDevice {
    pub present: bool,
    pub percentage: f64,
    pub state: u32,
    pub warning_level: u32,
}

#[zbus::interface(name = "org.freedesktop.UPower.Device")]
impl DisplayDevice {
    #[zbus(property)]
    fn is_present(&self) -> bool {
        self.present
    }

    /// A battery.
    #[zbus(property, name = "Type")]
    fn kind(&self) -> u32 {
        2
    }

    #[zbus(property)]
    fn percentage(&self) -> f64 {
        self.percentage
    }

    #[zbus(property)]
    fn state(&self) -> u32 {
        self.state
    }

    #[zbus(property)]
    fn warning_level(&self) -> u32 {
        self.warning_level
    }
}

/// A fake UPower, which leaves the bus when dropped.
pub struct FakeUPower {
    connection: Connection,
}

impl FakeUPower {
    /// Takes UPower's name on `bus`, with `device` as its display device.
    pub fn start(bus: &SystemBus, device: DisplayDevice) -> anyhow::Result<FakeUPower> {
        let connection = Builder::address(bus.address())?
            .serve_at(DISPLAY_DEVICE, device)?
            .name(BUS_NAME)?
            .build()?;
        Ok(FakeUPower { connection })
    }

    /// Replaces what the display device tells, and announces it with one
    /// signal, as UPower does.
    pub fn set(&self, device: DisplayDevice) -> anyhow::Result<()> {
        let served = self
            .connection
            .object_server()
            .interface::<_, DisplayDevice>(DISPLAY_DEVICE)
            .context("the display device is not served")?;
        let mut current = served.get_mut();
        *current = device;
        async_io::block_on(current.percentage_changed(served.signal_emitter()))?;
        Ok(())
    }
}
