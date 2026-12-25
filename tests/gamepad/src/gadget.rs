//! A wired Xbox 360 controller as a USB gadget on the dummy host controller.
//!
//! `dummy_hcd` gives the guest a USB host controller and a device controller
//! wired to each other. A configfs gadget with the controller's device
//! descriptor and a FunctionFS function with its interface (vendor class
//! 0xff/0x5d/0x01, an interrupt IN and an interrupt OUT endpoint) appear on
//! that host controller as the real controller would on a USB port: xpad binds
//! it, and InputPlumber takes it through its "Microsoft X-Box 360 pad" profile
//! as a physical device.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use rustix::io::Errno;
use rustix::mount::{MountFlags, mount};

use crate::xpad::REPORT_LEN;

const GADGETS: &str = "/sys/kernel/config/usb_gadget";
const NAME: &str = "hearth-test-gamepad";
const FUNCTION: &str = "ffs.xpad";
const FUNCTIONFS: &str = "/run/hearth-test-gamepad";
const DEVICE_CONTROLLERS: &str = "/sys/class/udc";
const INPUT_DEVICES: &str = "/sys/class/input";
/// The USB host controller of `dummy_hcd`, in the paths of the devices on it.
const HOST_CONTROLLER: &str = "/dummy_hcd.";

/// Waits until the guest's driver has taken the controller.
const DRIVER_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// The device descriptor fields and strings of the wired controller.
const DEVICE: [(&str, &str); 7] = [
    ("idVendor", "0x045e"),
    ("idProduct", "0x028e"),
    ("bcdDevice", "0x0114"),
    ("bcdUSB", "0x0200"),
    ("bDeviceClass", "0xff"),
    ("bDeviceSubClass", "0xff"),
    ("bDeviceProtocol", "0xff"),
];
const MANUFACTURER: &str = "\u{a9}Microsoft Corporation";
const PRODUCT: &str = "Controller";

/// FunctionFS magic numbers and flags (`include/uapi/linux/usb/functionfs.h`).
const DESCRIPTORS_MAGIC_V2: u32 = 3;
const STRINGS_MAGIC: u32 = 2;
const HAS_FS_DESC: u32 = 1;
const HAS_HS_DESC: u32 = 2;
const EVENT_LEN: usize = 12;
const EVENT_ENABLE: u8 = 2;

/// The interface and its two endpoints, for full speed and high speed: 32-byte
/// interrupt packets polled every 4 ms in and 8 ms out (high speed counts
/// intervals as powers of two of 125 µs).
fn descriptors() -> Vec<u8> {
    let interface = [9, 4, 0, 0, 2, 0xff, 0x5d, 0x01, 0];
    let endpoints = |interval_in, interval_out| {
        [
            [7, 5, 0x81, 3, 32, 0, interval_in],
            [7, 5, 0x02, 3, 32, 0, interval_out],
        ]
    };
    let mut body = Vec::new();
    for [input, output] in [endpoints(4, 8), endpoints(6, 7)] {
        body.extend_from_slice(&interface);
        body.extend_from_slice(&input);
        body.extend_from_slice(&output);
    }
    let header_len = 5 * 4;
    let mut descriptors = Vec::with_capacity(header_len + body.len());
    for value in [
        DESCRIPTORS_MAGIC_V2,
        (header_len + body.len()) as u32,
        HAS_FS_DESC | HAS_HS_DESC,
        3,
        3,
    ] {
        descriptors.extend_from_slice(&value.to_le_bytes());
    }
    descriptors.extend_from_slice(&body);
    descriptors
}

/// No interface strings.
fn string_table() -> Vec<u8> {
    [STRINGS_MAGIC, 16, 0, 0]
        .iter()
        .flat_map(|value: &u32| value.to_le_bytes())
        .collect()
}

pub struct Gadget {
    /// Kept open: closing it removes the function, and the controller with it.
    control: File,
    input: File,
}

impl Gadget {
    /// Creates the gadget and plugs it in.
    pub fn connect() -> Result<Self> {
        let gadget = Path::new(GADGETS).join(NAME);
        create_dir(&gadget)?;
        for (name, value) in DEVICE {
            write(&gadget.join(name), value)?;
        }
        let strings = gadget.join("strings/0x409");
        create_dir(&strings)?;
        write(&strings.join("manufacturer"), MANUFACTURER)?;
        write(&strings.join("product"), PRODUCT)?;
        let config = gadget.join("configs/c.1");
        create_dir(&config)?;
        write(&config.join("MaxPower"), "500")?;
        let function = gadget.join("functions").join(FUNCTION);
        create_dir(&function)?;
        symlink(&function, config.join(FUNCTION))
            .with_context(|| format!("linking {} into its configuration", function.display()))?;

        create_dir(Path::new(FUNCTIONFS))?;
        mount("xpad", FUNCTIONFS, "functionfs", MountFlags::empty(), None)
            .with_context(|| format!("mounting FunctionFS on {FUNCTIONFS}"))?;
        let functionfs = Path::new(FUNCTIONFS);
        let mut control = open(
            &functionfs.join("ep0"),
            OpenOptions::new().read(true).write(true),
        )?;
        control
            .write_all(&descriptors())
            .context("writing the interface descriptors")?;
        control
            .write_all(&string_table())
            .context("writing the strings")?;

        let input = open(&functionfs.join("ep1"), OpenOptions::new().write(true))?;
        let mut gadget = Self { control, input };
        gadget.plug_in()?;
        Ok(gadget)
    }

    /// Binds the gadget to the dummy device controller and waits until the host has
    /// configured it.
    pub fn plug_in(&mut self) -> Result<()> {
        write(&bound_controller(), &device_controller()?)?;
        wait_enabled(&mut self.control)?;
        let mut output = open(
            &Path::new(FUNCTIONFS).join("ep2"),
            OpenOptions::new().read(true),
        )?;
        // The driver writes LED and rumble commands; reading them keeps its output queue
        // moving. The read fails when the gadget is unplugged.
        thread::spawn(move || {
            let mut command = [0; 64];
            while output.read(&mut command).is_ok() {}
        });
        Ok(())
    }

    pub fn unplug(&mut self) -> Result<()> {
        write(&bound_controller(), "\n")
    }

    /// Waits until the guest's driver has made an evdev node for the controller.
    pub fn wait_driver(&self) -> Result<()> {
        let deadline = Instant::now() + DRIVER_TIMEOUT;
        while !self.nodes()?.iter().any(|node| node.contains("event")) {
            ensure!(Instant::now() < deadline, "no driver took the gamepad");
            thread::sleep(POLL_INTERVAL);
        }
        Ok(())
    }

    /// The device nodes that the guest has for the controller.
    pub fn nodes(&self) -> Result<Vec<String>> {
        let context = || format!("listing {INPUT_DEVICES}");
        let mut nodes = Vec::new();
        for entry in fs::read_dir(INPUT_DEVICES).with_context(context)? {
            let entry = entry.with_context(context)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_ours = fs::canonicalize(entry.path())
                .is_ok_and(|device| device.to_string_lossy().contains(HOST_CONTROLLER));
            if is_ours && (name.starts_with("event") || name.starts_with("js")) {
                nodes.push(format!("/dev/input/{name}"));
            }
        }
        Ok(nodes)
    }

    pub fn send(&mut self, report: &[u8; REPORT_LEN]) -> io::Result<()> {
        self.input.write_all(report)
    }
}

/// The attribute that names the device controller the gadget is bound to.
fn bound_controller() -> PathBuf {
    Path::new(GADGETS).join(NAME).join("UDC")
}

/// The dummy device controller, the only one in the guest.
fn device_controller() -> Result<String> {
    let mut names = fs::read_dir(DEVICE_CONTROLLERS)
        .with_context(|| format!("listing {DEVICE_CONTROLLERS}"))?
        .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()));
    match names.next().transpose()? {
        Some(name) if name.starts_with("dummy_udc") => Ok(name),
        Some(name) => bail!("{name} is not the dummy device controller"),
        None => bail!("no USB device controller: is dummy_hcd loaded?"),
    }
}

/// Reads FunctionFS events until the host has configured the gadget.
fn wait_enabled(control: &mut File) -> Result<()> {
    let mut events = [0; EVENT_LEN * 4];
    loop {
        let len = match control.read(&mut events) {
            // Unplugging it cancelled a request of the driver, which the first read tells.
            Err(err) if Errno::from_io_error(&err) == Some(Errno::IDRM) => continue,
            len => len.context("reading FunctionFS events")?,
        };
        if len == 0 {
            bail!("FunctionFS closed before the host configured the gadget");
        }
        if events[..len]
            .chunks_exact(EVENT_LEN)
            .any(|event| event[8] == EVENT_ENABLE)
        {
            return Ok(());
        }
    }
}

fn create_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path).with_context(|| format!("creating {}", path.display()))
}

fn write(path: &Path, value: &str) -> Result<()> {
    fs::write(path, value).with_context(|| format!("writing {}", path.display()))
}

fn open(path: &Path, options: &OpenOptions) -> Result<File> {
    options
        .open(path)
        .with_context(|| format!("opening {}", path.display()))
}
