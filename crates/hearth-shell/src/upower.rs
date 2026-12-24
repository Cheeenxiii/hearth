//! The console's battery, through UPower's display device
//! (`docs/design/feedback.md`, "Battery"), and those of the controllers.

use std::collections::HashMap;
use std::path::PathBuf;

use async_io::Timer;
use futures_util::{StreamExt, stream};
use tracing::error;
use zbus::fdo::PropertiesProxy;
use zbus::message::Type;
use zbus::names::InterfaceName;
use zbus::{Connection, MatchRule, MessageStream, OwnedObjectPath, OwnedVariant, Proxy};

use crate::state::{Battery, Charge, ControllerBattery, Input, Warning};
use hearth_system::bus::{RECONNECT_AFTER, system};

const DESTINATION: &str = "org.freedesktop.UPower";
/// The manager, over the devices.
const MANAGER: &str = "/org/freedesktop/UPower";
/// The device that stands for every battery of the console.
const PATH: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const DEVICE: InterfaceName<'static> =
    InterfaceName::from_static_str_unchecked("org.freedesktop.UPower.Device");

/// The most signals that one reading answers.
const SIGNALS_AT_ONCE: usize = 64;

/// `Type` of a battery.
const BATTERY: u32 = 2;
/// `Type` of a controller.
const GAMING_INPUT: u32 = 12;

type Properties = HashMap<String, OwnedVariant>;

/// Reports the batteries at each change, for as long as the process lives.
pub async fn watch(report: impl Fn(Input)) {
    watch_on(system, report).await;
}

/// Reports the batteries of the bus that `connect` reaches.
async fn watch_on(connect: impl AsyncFn() -> zbus::Result<Connection>, report: impl Fn(Input)) {
    let mut lost = false;
    loop {
        let result = match connect().await {
            Ok(bus) => follow(&bus, &report, || lost = false).await,
            Err(error) => Err(error),
        };
        if !std::mem::replace(&mut lost, true) {
            let error = result.err().map(|error| error.to_string());
            error!(error, "cannot follow the battery: none shows");
            report(Input::Battery(None));
            report(Input::ControllerBatteries(Vec::new()));
        }
        Timer::after(RECONNECT_AFTER).await;
    }
}

/// Follows the batteries until the bus connection ends or UPower no longer
/// answers; `following` runs once it does.
async fn follow(
    bus: &Connection,
    report: &impl Fn(Input),
    following: impl FnOnce(),
) -> zbus::Result<()> {
    let device = PropertiesProxy::new(bus, DESTINATION, PATH).await?;
    let signals = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(DESTINATION)
        .path_namespace(MANAGER)
        .build()?;
    let changed = MessageStream::for_match_rule(signals, bus, None).await?;
    // UPower tells of no change when it stops, nor when it starts again.
    let owner = device.inner().receive_owner_changed().await?;
    // One reading answers a burst of signals.
    let mut events =
        stream::select(changed.map(|_| ()), owner.map(|_| ())).ready_chunks(SIGNALS_AT_ONCE);
    let mut last = battery(&device.get_all(DEVICE).await?, None)?;
    let mut last_controllers = controller_batteries(bus).await?;
    following();
    report(Input::Battery(last));
    report(Input::ControllerBatteries(last_controllers.clone()));
    while events.next().await.is_some() {
        let battery = battery(&device.get_all(DEVICE).await?, last)?;
        if battery != last {
            last = battery;
            report(Input::Battery(last));
        }
        let controllers = controller_batteries(bus).await?;
        if controllers != last_controllers {
            last_controllers.clone_from(&controllers);
            report(Input::ControllerBatteries(controllers));
        }
    }
    Ok(())
}

async fn controller_batteries(bus: &Connection) -> zbus::Result<Vec<ControllerBattery>> {
    let manager = Proxy::new(bus, DESTINATION, MANAGER, DESTINATION).await?;
    let devices: Vec<OwnedObjectPath> = manager.call("EnumerateDevices", &()).await?;
    let mut batteries = Vec::new();
    for path in devices {
        let device = PropertiesProxy::new(bus, DESTINATION, path).await?;
        // One that goes meanwhile is told of by a signal.
        if let Ok(properties) = device.get_all(DEVICE).await {
            batteries.extend(controller_battery(&properties)?);
        }
    }
    Ok(batteries)
}

/// The battery of a controller; none for another device.
fn controller_battery(properties: &Properties) -> zbus::Result<Option<ControllerBattery>> {
    let property = |name| properties.get(name).ok_or(zbus::Error::InvalidReply);
    let kind: u32 = property("Type")?.try_into()?;
    let present: bool = property("IsPresent")?.try_into()?;
    if kind != GAMING_INPUT || !present {
        return Ok(None);
    }
    let syspath: &str = property("NativePath")?.try_into()?;
    let serial: &str = property("Serial")?.try_into()?;
    Ok(Some(ControllerBattery {
        syspath: PathBuf::from(syspath),
        serial: serial.to_owned(),
        percent: percent(properties)?,
    }))
}

fn percent(properties: &Properties) -> zbus::Result<u8> {
    let percentage = properties
        .get("Percentage")
        .ok_or(zbus::Error::InvalidReply)?;
    let percentage: f64 = percentage.try_into()?;
    Ok(percentage.round().clamp(0.0, 100.0) as u8)
}

/// The battery of the console that `properties` describe, `last` being the one
/// before; none on a console without one.
fn battery(properties: &Properties, last: Option<Battery>) -> zbus::Result<Option<Battery>> {
    let property = |name| properties.get(name).ok_or(zbus::Error::InvalidReply);
    let present: bool = property("IsPresent")?.try_into()?;
    let kind: u32 = property("Type")?.try_into()?;
    if !present || kind != BATTERY {
        return Ok(None);
    }
    let charge = match property("State")?.try_into()? {
        // Charging, or waiting to.
        1_u32 | 5 => Charge::Charging,
        4 => Charge::Full,
        // Unknown, as UPower may tell between two others.
        0 => last.map_or(Charge::Discharging, |last| last.charge),
        _ => Charge::Discharging,
    };
    let warning = match property("WarningLevel")?.try_into()? {
        3_u32 => Warning::Low,
        // Critical, or about to power off.
        4 | 5 => Warning::Critical,
        _ => Warning::None,
    };
    Ok(Some(Battery {
        percent: percent(properties)?,
        charge,
        warning,
    }))
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use async_io::block_on;
    use hearth_test_inputplumber::{DisplayDevice, FakeUPower, SystemBus};
    use zbus::Variant;
    use zbus::connection::Builder;

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(10);

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const DISCHARGING: DisplayDevice = DisplayDevice {
        present: true,
        percentage: 15.4,
        state: 2,
        warning_level: 3,
    };

    /// What the shell is told of the batteries of `bus`.
    fn follow_on(bus: &SystemBus) -> mpsc::Receiver<Input> {
        let address = bus.address().to_owned();
        let (sender, reports) = mpsc::channel();
        thread::spawn(move || {
            block_on(watch_on(
                async || Builder::address(address.as_str()).build().await,
                |input| {
                    // The test may have ended.
                    let _ = sender.send(input);
                },
            ));
        });
        reports
    }

    #[test]
    fn the_battery_is_reported_at_each_change_and_across_a_restart_of_upower() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let upower = FakeUPower::start(&bus, DISCHARGING)?;
        let reports = follow_on(&bus);
        let next = || {
            loop {
                match reports.recv_timeout(TIMEOUT)? {
                    Input::Battery(battery) => return Ok::<_, mpsc::RecvTimeoutError>(battery),
                    Input::ControllerBatteries(controllers) => assert_eq!(controllers, []),
                    other => panic!("{other:?}"),
                }
            }
        };
        let low = Battery {
            percent: 15,
            charge: Charge::Discharging,
            warning: Warning::Low,
        };
        let charging = Battery {
            charge: Charge::Charging,
            warning: Warning::None,
            ..low
        };
        assert_eq!(next()?, Some(low));
        for (state, percentage) in [(1, 15.0), (0, 16.0)] {
            upower.set(DisplayDevice {
                state,
                percentage,
                warning_level: 1,
                ..DISCHARGING
            })?;
            let charging = Battery {
                percent: percentage as u8,
                ..charging
            };
            assert_eq!(next()?, Some(charging), "in the state {state}");
        }

        drop(upower);
        assert_eq!(next()?, None, "without UPower");
        let upower = FakeUPower::start(&bus, DISCHARGING)?;
        assert_eq!(next()?, Some(low), "with UPower back");
        upower.set(DisplayDevice {
            present: false,
            ..DISCHARGING
        })?;
        assert_eq!(next()?, None, "a console without a battery");
        Ok(())
    }

    #[test]
    fn the_battery_of_a_controller_is_reported_while_it_is_connected() -> TestResult {
        const ADDRESS: &str = "E4:17:D8:00:00:01";
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let upower = FakeUPower::start(&bus, DISCHARGING)?;
        let reports = follow_on(&bus);
        let next = || {
            loop {
                match reports.recv_timeout(TIMEOUT)? {
                    Input::ControllerBatteries(controllers) => {
                        return Ok::<_, mpsc::RecvTimeoutError>(controllers);
                    }
                    Input::Battery(_) => {}
                    other => panic!("{other:?}"),
                }
            }
        };
        assert_eq!(next()?, []);
        upower.connect_controller(ADDRESS, 79.6)?;
        let battery = ControllerBattery {
            syspath: PathBuf::new(),
            serial: ADDRESS.to_owned(),
            percent: 80,
        };
        assert_eq!(next()?, [battery]);
        upower.disconnect_controller(ADDRESS)?;
        assert_eq!(next()?, []);
        Ok(())
    }

    #[test]
    fn the_values_of_upower_are_read_as_it_defines_them() -> TestResult {
        let read = |kind: u32, state: u32, level: u32| -> zbus::Result<Option<Battery>> {
            let properties = [
                ("IsPresent", Variant::from(true)),
                ("Type", Variant::from(kind)),
                ("Percentage", Variant::from(50.0)),
                ("State", Variant::from(state)),
                ("WarningLevel", Variant::from(level)),
            ];
            let properties = properties
                .into_iter()
                .map(|(name, value)| Ok((name.to_owned(), value.try_to_owned()?)))
                .collect::<zbus::Result<_>>()?;
            battery(&properties, None)
        };
        for (state, charge) in [
            (0, Charge::Discharging),
            (1, Charge::Charging),
            (2, Charge::Discharging),
            (3, Charge::Discharging),
            (4, Charge::Full),
            (5, Charge::Charging),
            (6, Charge::Discharging),
        ] {
            let read = read(BATTERY, state, 1)?.map(|battery| battery.charge);
            assert_eq!(read, Some(charge), "the state {state}");
        }
        for (level, warning) in [
            (0, Warning::None),
            (1, Warning::None),
            (2, Warning::None),
            (3, Warning::Low),
            (4, Warning::Critical),
            (5, Warning::Critical),
        ] {
            let read = read(BATTERY, 2, level)?.map(|battery| battery.warning);
            assert_eq!(read, Some(warning), "the warning level {level}");
        }
        for kind in [0, 1, 3] {
            assert_eq!(read(kind, 2, 1)?, None, "the type {kind}");
        }
        Ok(())
    }
}
