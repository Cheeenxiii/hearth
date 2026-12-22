//! The console's battery, through UPower's display device
//! (`docs/design/feedback.md`, "Battery").

use std::collections::HashMap;
use std::time::Duration;

use async_io::Timer;
use futures_util::{StreamExt, stream};
use tracing::error;
use zbus::fdo::PropertiesProxy;
use zbus::names::InterfaceName;
use zbus::{Connection, OwnedVariant};

use crate::logind;
use crate::state::{Battery, Charge, Input, Warning};

const DESTINATION: &str = "org.freedesktop.UPower";
/// The device that stands for every battery of the console.
const PATH: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const DEVICE: InterfaceName<'static> =
    InterfaceName::from_static_str_unchecked("org.freedesktop.UPower.Device");
/// Between two attempts to follow UPower.
const RECONNECT_AFTER: Duration = Duration::from_secs(1);

/// `Type` of a battery.
const BATTERY: u32 = 2;

/// Reports the battery at each change, for as long as the process lives.
pub async fn watch(report: impl Fn(Input)) {
    watch_on(logind::system, report).await;
}

/// Reports the battery of the bus that `connect` reaches.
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
        }
        Timer::after(RECONNECT_AFTER).await;
    }
}

/// Follows the battery until the bus connection ends or UPower no longer
/// answers; `following` runs once it does.
async fn follow(
    bus: &Connection,
    report: &impl Fn(Input),
    following: impl FnOnce(),
) -> zbus::Result<()> {
    let device = PropertiesProxy::new(bus, DESTINATION, PATH).await?;
    let changed = device.receive_properties_changed().await?;
    // UPower tells of no change when it stops, nor when it starts again.
    let owner = device.inner().receive_owner_changed().await?;
    let mut events = stream::select(changed.map(|_| ()), owner.map(|_| ()));
    let mut last = battery(&device.get_all(DEVICE).await?, None)?;
    following();
    report(Input::Battery(last));
    while events.next().await.is_some() {
        last = battery(&device.get_all(DEVICE).await?, last)?;
        report(Input::Battery(last));
    }
    Ok(())
}

/// The battery that `properties` describe, `last` being the one before; none
/// on a console without one.
fn battery(
    properties: &HashMap<String, OwnedVariant>,
    last: Option<Battery>,
) -> zbus::Result<Option<Battery>> {
    let property = |name| properties.get(name).ok_or(zbus::Error::InvalidReply);
    let present: bool = property("IsPresent")?.try_into()?;
    let kind: u32 = property("Type")?.try_into()?;
    if !present || kind != BATTERY {
        return Ok(None);
    }
    let percentage: f64 = property("Percentage")?.try_into()?;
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
        percent: percentage.round().clamp(0.0, 100.0) as u8,
        charge,
        warning,
    }))
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;

    use async_io::block_on;
    use hearth_test_inputplumber::{DisplayDevice, FakeUPower, SystemBus};
    use zbus::Variant;
    use zbus::connection::Builder;

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(10);

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn the_battery_is_reported_at_each_change_and_across_a_restart_of_upower() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let discharging = DisplayDevice {
            present: true,
            percentage: 15.4,
            state: 2,
            warning_level: 3,
        };
        let upower = FakeUPower::start(&bus, discharging)?;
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
        let next = || match reports.recv_timeout(TIMEOUT) {
            Ok(Input::Battery(battery)) => Ok(battery),
            Ok(other) => Err(format!("{other:?}")),
            Err(error) => Err(error.to_string()),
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
        for state in [1, 0] {
            upower.set(DisplayDevice {
                state,
                warning_level: 1,
                ..discharging
            })?;
            assert_eq!(next()?, Some(charging), "in the state {state}");
        }

        drop(upower);
        assert_eq!(next()?, None, "without UPower");
        let upower = FakeUPower::start(&bus, discharging)?;
        assert_eq!(next()?, Some(low), "with UPower back");
        upower.set(DisplayDevice {
            present: false,
            ..discharging
        })?;
        assert_eq!(next()?, None, "a console without a battery");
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
