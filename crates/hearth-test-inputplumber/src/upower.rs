//! A stand-in for UPower, limited to its display device, to the limit of the charge
//! of batteries and to the batteries of controllers.

use anyhow::Context;
use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::blocking::object_server::InterfaceRef;
use zbus::object_server::{Interface, SignalEmitter};
use zbus::zvariant::{ObjectPath, OwnedObjectPath};

use crate::SystemBus;

const BUS_NAME: &str = "org.freedesktop.UPower";
const MANAGER: &str = "/org/freedesktop/UPower";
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

/// The battery of a controller connected over Bluetooth, as BlueZ tells UPower
/// of it.
struct ControllerDevice {
    address: String,
    percentage: f64,
}

#[zbus::interface(name = "org.freedesktop.UPower.Device")]
impl ControllerDevice {
    #[zbus(property)]
    fn native_path(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn serial(&self) -> &str {
        &self.address
    }

    #[zbus(property)]
    fn is_present(&self) -> bool {
        true
    }

    /// A gaming input device.
    #[zbus(property, name = "Type")]
    fn kind(&self) -> u32 {
        12
    }

    #[zbus(property)]
    fn percentage(&self) -> f64 {
        self.percentage
    }
}

/// A battery of the console, whose charge may stop at `end`.
struct BatteryDevice {
    end: Option<u32>,
    limited: bool,
    /// Whether it refuses to change its limit.
    refuses: bool,
}

#[zbus::interface(name = "org.freedesktop.UPower.Device")]
impl BatteryDevice {
    #[zbus(property)]
    fn is_present(&self) -> bool {
        true
    }

    /// A battery.
    #[zbus(property, name = "Type")]
    fn kind(&self) -> u32 {
        2
    }

    #[zbus(property)]
    fn charge_threshold_supported(&self) -> bool {
        self.end.is_some()
    }

    #[zbus(property)]
    fn charge_threshold_enabled(&self) -> bool {
        self.limited
    }

    #[zbus(property)]
    fn charge_end_threshold(&self) -> u32 {
        self.end.unwrap_or_default()
    }

    async fn enable_charge_threshold(
        &mut self,
        on: bool,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        if self.end.is_none() {
            return Err(zbus::fdo::Error::NotSupported(
                "the battery has no charge limit".to_owned(),
            ));
        }
        if self.refuses {
            return Err(zbus::fdo::Error::Failed(
                "the battery refuses the limit".to_owned(),
            ));
        }
        self.limited = on;
        self.charge_threshold_enabled_changed(&emitter).await?;
        Ok(())
    }
}

/// UPower itself, with the paths of its devices but the display device.
#[derive(Default)]
struct Manager {
    devices: Vec<OwnedObjectPath>,
}

#[zbus::interface(name = "org.freedesktop.UPower")]
impl Manager {
    fn enumerate_devices(&self) -> Vec<OwnedObjectPath> {
        self.devices.clone()
    }

    #[zbus(signal)]
    async fn device_added(emitter: &SignalEmitter<'_>, device: ObjectPath<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn device_removed(
        emitter: &SignalEmitter<'_>,
        device: ObjectPath<'_>,
    ) -> zbus::Result<()>;
}

/// A fake UPower, which leaves the bus when dropped.
pub struct FakeUPower {
    connection: Connection,
}

impl FakeUPower {
    /// Takes UPower's name on `bus`, with `device` as its display device.
    pub fn start(bus: &SystemBus, device: DisplayDevice) -> anyhow::Result<FakeUPower> {
        let connection = Builder::address(bus.address())?
            .serve_at(MANAGER, Manager::default())?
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

    /// Connects a controller of the Bluetooth `address`, with its battery at
    /// `percentage`.
    pub fn connect_controller(&self, address: &str, percentage: f64) -> anyhow::Result<()> {
        let device = ControllerDevice {
            address: address.to_owned(),
            percentage,
        };
        self.connect(controller_path(address)?, device)
    }

    /// Connects a battery of the console; `limit` is the charge that its limit stops at,
    /// where it has one.
    pub fn connect_battery(&self, name: &str, limit: Option<u32>) -> anyhow::Result<()> {
        let device = BatteryDevice {
            end: limit,
            limited: false,
            refuses: false,
        };
        self.connect(battery_path(name)?, device)
    }

    /// Has a battery of the console refuse to change its limit from now on.
    pub fn refuse_charge_limit(&self, name: &str) -> anyhow::Result<()> {
        let server = self.connection.object_server();
        let battery = server.interface::<_, BatteryDevice>(battery_path(name)?)?;
        battery.get_mut().refuses = true;
        Ok(())
    }

    fn connect(&self, path: OwnedObjectPath, device: impl Interface) -> anyhow::Result<()> {
        self.connection.object_server().at(&path, device)?;
        let manager = self.manager()?;
        manager.get_mut().devices.push(path.clone());
        async_io::block_on(Manager::device_added(
            manager.signal_emitter(),
            path.as_ref(),
        ))?;
        Ok(())
    }

    pub fn disconnect_controller(&self, address: &str) -> anyhow::Result<()> {
        self.disconnect::<ControllerDevice>(&controller_path(address)?)
    }

    pub fn disconnect_battery(&self, name: &str) -> anyhow::Result<()> {
        self.disconnect::<BatteryDevice>(&battery_path(name)?)
    }

    fn disconnect<D: Interface>(&self, path: &OwnedObjectPath) -> anyhow::Result<()> {
        let manager = self.manager()?;
        manager.get_mut().devices.retain(|device| device != path);
        self.connection.object_server().remove::<D, _>(path)?;
        async_io::block_on(Manager::device_removed(
            manager.signal_emitter(),
            path.as_ref(),
        ))?;
        Ok(())
    }

    fn manager(&self) -> anyhow::Result<InterfaceRef<Manager>> {
        self.connection
            .object_server()
            .interface(MANAGER)
            .context("the manager is not served")
    }
}

fn battery_path(name: &str) -> anyhow::Result<OwnedObjectPath> {
    Ok(OwnedObjectPath::try_from(format!(
        "{MANAGER}/devices/battery_{name}"
    ))?)
}

fn controller_path(address: &str) -> anyhow::Result<OwnedObjectPath> {
    let name = address.replace(':', "_");
    Ok(OwnedObjectPath::try_from(format!(
        "{MANAGER}/devices/gaming_input_{name}"
    ))?)
}
