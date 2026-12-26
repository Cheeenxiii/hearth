//! A wired Xbox 360 controller as a USB gadget on a virtual host controller.
//!
//! `usbip-vudc` gives the guest a USB device controller and `vhci-hcd` a host
//! controller, which a pair of sockets wires to each other. The kernels of both
//! Arch Linux and Arch Linux ARM have them. A configfs gadget with the controller's device
//! descriptor and a FunctionFS function with its interface (vendor class
//! 0xff/0x5d/0x01, an interrupt IN and an interrupt OUT endpoint) appear on
//! that host controller as the real controller would on a USB port: xpad binds
//! it, and InputPlumber takes it through its "Microsoft X-Box 360 pad" profile
//! as a physical device.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd as _,
        unix::{fs::symlink, net::UnixStream},
    },
    path::Path,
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
const DEVICE_CONTROLLER: &str = "usbip-vudc.0";
/// Takes the device controller's end of the wire, or -1 to cut it.
const DEVICE_SOCKET: &str = "/sys/devices/platform/usbip-vudc.0/usbip_sockfd";
/// Tells whether the device controller is wired: [`DEVICE_FREE`] if not.
const DEVICE_STATUS: &str = "/sys/devices/platform/usbip-vudc.0/usbip_status";
/// Takes a port, the host controller's end of the wire, a number for the device and its speed.
const HOST_ATTACH: &str = "/sys/devices/platform/vhci_hcd.0/attach";
/// Has a line for each port of the host controller: a free one is [`PORT_FREE`].
const HOST_STATUS: &str = "/sys/devices/platform/vhci_hcd.0/status";
/// `SDEV_ST_AVAILABLE` and `VDEV_ST_NULL` of the kernel (`include/uapi/linux/usbip.h`).
const DEVICE_FREE: &str = "1";
const PORT_FREE: &str = "004";
/// `USB_SPEED_HIGH` of the kernel (`include/uapi/linux/usb/ch9.h`).
const HIGH_SPEED: u32 = 3;
const INPUT_DEVICES: &str = "/sys/class/input";
/// The virtual host controller, in the paths of the devices on it.
const HOST_CONTROLLER: &str = "/vhci_hcd.0/";

/// Waits until the guest's driver has taken the controller.
pub const DRIVER_TIMEOUT: Duration = Duration::from_secs(10);
/// Waits until both controllers have let go of the wire.
const UNPLUG_TIMEOUT: Duration = Duration::from_secs(10);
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

        write(&gadget.join("UDC"), DEVICE_CONTROLLER)?;
        let input = open(&functionfs.join("ep1"), OpenOptions::new().write(true))?;
        let mut gadget = Self { control, input };
        gadget.plug_in()?;
        Ok(gadget)
    }

    /// Plugs the gadget into the host controller and waits until the host has configured it.
    pub fn plug_in(&mut self) -> Result<()> {
        wire()?;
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
        write(Path::new(DEVICE_SOCKET), "-1")?;
        let deadline = Instant::now() + UNPLUG_TIMEOUT;
        while !is_unwired()? {
            ensure!(Instant::now() < deadline, "the gamepad is still plugged in");
            thread::sleep(POLL_INTERVAL);
        }
        Ok(())
    }

    /// Waits up to `limit` until the guest's driver has made an evdev node for the controller.
    pub fn wait_driver(&self, limit: Duration) -> Result<()> {
        let deadline = Instant::now() + limit;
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

/// Wires the device controller to the first port of the host controller. The kernel keeps
/// both sockets.
fn wire() -> Result<()> {
    let (device, host) = UnixStream::pair().context("making the wire")?;
    write(Path::new(DEVICE_SOCKET), &device.as_raw_fd().to_string())?;
    write(
        Path::new(HOST_ATTACH),
        &format!("0 {} 1 {HIGH_SPEED}", host.as_raw_fd()),
    )
}

/// Whether neither controller is wired to the other any more.
fn is_unwired() -> Result<bool> {
    let read = |path| fs::read_to_string(path).with_context(|| format!("reading {path}"));
    // The first port has the first line under the header, and its state the third column.
    let ports = read(HOST_STATUS)?;
    let port = ports
        .lines()
        .nth(1)
        .and_then(|line| line.split_whitespace().nth(2));
    Ok(read(DEVICE_STATUS)?.trim() == DEVICE_FREE && port == Some(PORT_FREE))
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
