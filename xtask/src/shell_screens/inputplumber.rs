//! A private system bus and a stand-in for InputPlumber on it: two
//! controllers that the compositor reports to the shell (ADR 0023), and the
//! D-Bus target through which the screenshots press buttons.
//!
//! It serves only what the compositor reads at start (the object manager's
//! listing, `GamepadOrder`, the composite devices' `Name`, `DbusDevices`,
//! `SourceDevicePaths` and `InterceptMode`) and emits `InputEvent`. The
//! compositor's level 2 harness has the complete model of InputPlumber.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use zbus::Connection;
use zbus::connection::Builder;
use zbus::fdo::ObjectManager;

const BUS_NAME: &str = "org.shadowblip.InputPlumber";
const ROOT: &str = "/org/shadowblip/InputPlumber";
const MANAGER: &str = "/org/shadowblip/InputPlumber/Manager";
const DBUS_DEVICE: &str = "org.shadowblip.Input.DBusDevice";

/// The controllers, by name; the first one presses the buttons.
const CONTROLLERS: [&str; 2] = ["Hearth Pad One", "Hearth Pad Two"];

/// Time between a press and its release.
const PRESS: Duration = Duration::from_millis(60);

/// A `dbus-daemon` serving as the system bus, stopped when dropped.
pub struct SystemBus {
    daemon: Child,
    address: String,
}

impl SystemBus {
    pub fn start(dir: &Path) -> Result<SystemBus> {
        let socket = dir.join("system_bus_socket");
        let config = dir.join("system-bus.conf");
        fs::write(
            &config,
            format!(
                r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>system</type>
  <listen>unix:path={}</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow user="*"/>
    <allow own="*"/>
    <allow send_destination="*"/>
    <allow receive_sender="*"/>
  </policy>
</busconfig>
"#,
                socket.display()
            ),
        )?;
        let mut daemon = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--nopidfile", "--print-address"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("cannot start dbus-daemon")?;
        let stdout = daemon.stdout.take().context("dbus-daemon has no stdout")?;
        let mut address = String::new();
        BufReader::new(stdout).read_line(&mut address)?;
        let address = address.trim().to_owned();
        if address.is_empty() {
            let _ = daemon.kill();
            bail!("dbus-daemon printed no address");
        }
        Ok(SystemBus { daemon, address })
    }

    /// The value for `DBUS_SYSTEM_BUS_ADDRESS`.
    pub fn address(&self) -> &str {
        &self.address
    }
}

impl Drop for SystemBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

struct Manager {
    order: Vec<String>,
}

#[zbus::interface(name = "org.shadowblip.InputManager")]
impl Manager {
    #[zbus(property)]
    fn gamepad_order(&self) -> Vec<String> {
        self.order.clone()
    }

    #[zbus(property)]
    fn set_gamepad_order(&mut self, order: Vec<String>) {
        self.order = order;
    }
}

struct CompositeDevice {
    name: String,
    target: String,
    mode: u32,
}

#[zbus::interface(name = "org.shadowblip.Input.CompositeDevice")]
impl CompositeDevice {
    #[zbus(property)]
    fn name(&self) -> String {
        self.name.clone()
    }

    #[zbus(property)]
    fn dbus_devices(&self) -> Vec<String> {
        vec![self.target.clone()]
    }

    #[zbus(property)]
    fn source_device_paths(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property)]
    fn intercept_mode(&self) -> u32 {
        self.mode
    }

    #[zbus(property)]
    fn set_intercept_mode(&mut self, mode: u32) {
        self.mode = mode;
    }
}

/// The stand-in, served until dropped.
pub struct InputPlumber {
    connection: Connection,
    /// The D-Bus target of the first controller.
    target: String,
}

impl InputPlumber {
    pub fn start(bus: &SystemBus) -> Result<InputPlumber> {
        let devices: Vec<(String, String)> = (0..CONTROLLERS.len())
            .map(|index| {
                (
                    format!("{ROOT}/CompositeDevice{index}"),
                    format!("{ROOT}/devices/target/dbus{index}"),
                )
            })
            .collect();
        let mut builder = Builder::address(bus.address())
            .serve_at(ROOT, ObjectManager)
            .serve_at(
                MANAGER,
                Manager {
                    order: devices.iter().map(|(device, _)| device.clone()).collect(),
                },
            );
        for ((device, target), name) in devices.iter().zip(CONTROLLERS) {
            builder = builder.serve_at(
                device.as_str(),
                CompositeDevice {
                    name: name.to_owned(),
                    target: target.clone(),
                    mode: 0,
                },
            );
        }
        let connection = async_io::block_on(builder.name(BUS_NAME).build())
            .context("cannot serve InputPlumber on the private system bus")?;
        let target = devices
            .into_iter()
            .next()
            .map(|(_, target)| target)
            .context("no controller")?;
        Ok(InputPlumber { connection, target })
    }

    /// Presses and releases a button of the first controller, by the name
    /// of its `InputEvent` (`ui_accept`, `ui_guide`, ...).
    pub fn press(&self, event: &str) -> Result<()> {
        for value in [1.0, 0.0] {
            async_io::block_on(self.connection.emit_signal(
                None::<&str>,
                self.target.as_str(),
                DBUS_DEVICE,
                "InputEvent",
                &(event, value),
            ))
            .with_context(|| format!("cannot emit {event}"))?;
            thread::sleep(PRESS);
        }
        Ok(())
    }
}
