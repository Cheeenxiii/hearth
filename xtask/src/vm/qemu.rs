//! QEMU command line and UEFI firmware lookup.

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Result, bail};
use serde::Serialize;
use serde_json::json;

use super::ResultsDir;
use super::guest::{Credential, PAYLOAD_MOUNT_TAG, RESULTS_MOUNT_TAG};
use super::output::Output;
use super::twin::Dmi;
use super::{release, sound};
use crate::arch::Arch;
use crate::run_command;

/// QEMU's program for the machines of `arch`.
pub fn program(arch: Arch) -> &'static str {
    match arch {
        Arch::X86_64 => "qemu-system-x86_64",
        Arch::Arm64 => "qemu-system-aarch64",
    }
}

/// QMP device id of the virtio GPU, used for screen dumps.
pub const GPU_ID: &str = "gpu0";

/// Id of the console's disk, by which QMP reports its statistics.
pub const DISK_ID: &str = "disk0";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Accel {
    Kvm,
    Tcg,
}

impl Accel {
    /// KVM when `/dev/kvm` can be opened for reading and writing, TCG otherwise.
    pub fn detect() -> Self {
        let kvm = OpenOptions::new().read(true).write(true).open("/dev/kvm");
        if kvm.is_ok() { Self::Kvm } else { Self::Tcg }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Kvm => "kvm",
            Self::Tcg => "tcg",
        }
    }
}

/// A UEFI code image and its matching variable store template.
#[derive(Debug, PartialEq, Eq)]
pub struct Firmware {
    pub code: PathBuf,
    pub vars: PathBuf,
}

/// Names who added a key to the firmware's variables; any identifier will do.
const KEY_OWNER: &str = "35ed268f-e666-4cca-a57d-c572a709f18d";

/// Known locations of OVMF built with Secure Boot: Arch Linux, Debian/Ubuntu, Fedora.
const X86_64_FIRMWARE: &[(&str, &str)] = &[
    (
        "/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd",
        "/usr/share/edk2/x64/OVMF_VARS.4m.fd",
    ),
    (
        "/usr/share/OVMF/OVMF_CODE_4M.secboot.fd",
        "/usr/share/OVMF/OVMF_VARS_4M.fd",
    ),
    (
        "/usr/share/edk2/ovmf/OVMF_CODE.secboot.fd",
        "/usr/share/edk2/ovmf/OVMF_VARS.fd",
    ),
];

/// The same firmware for ARM, where Arch Linux and Debian/Ubuntu put it. Arch Linux builds
/// it without Secure Boot: it starts a kernel image whatever its signature.
const ARM64_FIRMWARE: &[(&str, &str)] = &[(
    "/usr/share/AAVMF/AAVMF_CODE.fd",
    "/usr/share/AAVMF/AAVMF_VARS.fd",
)];

impl Firmware {
    /// Uses `HEARTH_OVMF_CODE` and `HEARTH_OVMF_VARS` if set, else the first installed pair.
    pub fn find(arch: Arch) -> Result<Self> {
        let code = std::env::var_os("HEARTH_OVMF_CODE");
        let vars = std::env::var_os("HEARTH_OVMF_VARS");
        match (code, vars) {
            (Some(code), Some(vars)) => Ok(Self {
                code: code.into(),
                vars: vars.into(),
            }),
            (None, None) => match arch {
                Arch::X86_64 => X86_64_FIRMWARE,
                Arch::Arm64 => ARM64_FIRMWARE,
            }
            .iter()
            .map(|(code, vars)| Self {
                code: code.into(),
                vars: vars.into(),
            })
            .find(|firmware| firmware.code.is_file() && firmware.vars.is_file())
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "no UEFI firmware found; install it or set HEARTH_OVMF_CODE and \
                         HEARTH_OVMF_VARS"
                )
            }),
            _ => bail!("HEARTH_OVMF_CODE and HEARTH_OVMF_VARS must be set together"),
        }
    }

    /// Writes to `vars` a variable store with which the firmware starts only what
    /// `certificate` signed.
    pub fn trust(&self, certificate: &Path, vars: &Path) -> Result<()> {
        let mut command = Command::new("virt-fw-vars");
        command
            .args(["--loglevel", "warning", "--secure-boot", "--input"])
            .arg(&self.vars)
            .arg("--output")
            .arg(vars);
        for variable in ["--set-pk", "--add-kek", "--add-db"] {
            command.args([variable, KEY_OWNER]).arg(certificate);
        }
        run_command(&mut command)
    }
}

/// Everything that varies between VM runs.
pub struct Config<'a> {
    pub arch: Arch,
    pub accel: Accel,
    /// CPU model and properties of the machine. By default the host's with KVM; without, all
    /// that QEMU emulates, or for ARM the oldest processor that the image supports (ADR 0050).
    pub cpu_model: Option<&'a str>,
    pub memory_mib: u32,
    pub cpus: u32,
    pub firmware_code: &'a Path,
    pub results: &'a ResultsDir,
    /// Directory shared read-only with the guest as its test payload.
    pub payload: Option<&'a Path>,
    /// Disk image plugged in as a removable USB drive.
    pub usb_drive: Option<&'a Path>,
    /// Socket of an emulated Bluetooth adapter, plugged into the second serial port.
    pub bluetooth: Option<&'a Path>,
    /// Whether a cable leads to a network, which goes no further than its own addresses.
    pub cable: bool,
    /// What answers on that network in place of the server of the releases: a command, run
    /// for each connection.
    pub release: Option<&'a str>,
    /// Whether the machine has a keyboard.
    pub keyboard: bool,
    pub touch_screen: bool,
    pub dmi: Option<&'a Dmi>,
    pub guest_cid: u32,
    pub outputs: &'a [Output],
    /// Whether the driver of the graphics card is one that the initrd lacks.
    pub late_graphics: bool,
    pub credentials: &'a [Credential],
    pub kernel_cmdline: &'a str,
    /// Index of the output that is unplugged and plugged in again.
    pub television: Option<usize>,
    /// Whether the outputs are filmed, on a QMP socket of their own.
    pub films: bool,
    /// Whether the guest may restart; otherwise a restart ends QEMU.
    pub restarts: bool,
}

/// Arguments for [`program`], without its name.
pub fn args(config: &Config<'_>) -> Vec<String> {
    let results = config.results;
    let cpu = match (config.cpu_model, config.accel, config.arch) {
        (Some(model), _, _) => model,
        (None, Accel::Kvm, _) => "host",
        (None, Accel::Tcg, Arch::X86_64) => "max",
        (None, Accel::Tcg, Arch::Arm64) => "cortex-a53",
    };
    // The keyboard of a PC is on its PS/2 port.
    let machine = match (config.arch, config.keyboard) {
        (Arch::X86_64, true) => "q35,smm=on",
        (Arch::X86_64, false) => "q35,smm=on,i8042=off",
        (Arch::Arm64, _) => "virt",
    };
    let mut args: Vec<String> = [
        "-machine",
        machine,
        "-accel",
        config.accel.name(),
        "-cpu",
        cpu,
    ]
    .map(String::from)
    .into();
    if config.restarts {
        let log = results.resets_log().display().to_string();
        args.extend([
            "-d".to_owned(),
            "cpu_reset".to_owned(),
            "-D".to_owned(),
            log,
        ]);
    } else {
        // A guest restart ends QEMU like a power-off, so that it is seen.
        args.push("-no-reboot".to_owned());
    }
    let mut push = |option: &str, value: String| {
        args.push(option.to_owned());
        args.push(value);
    };
    if config.arch == Arch::X86_64 {
        // Only the firmware may write its variables, which hold the keys it trusts. OVMF
        // needs the machine's sleep to RAM off for that.
        push(
            "-global",
            "driver=cfi.pflash01,property=secure,value=on".to_owned(),
        );
        push("-global", "ICH9-LPC.disable_s3=1".to_owned());
    }
    push("-m", config.memory_mib.to_string());
    push("-smp", config.cpus.to_string());
    push(
        "-drive",
        format!(
            "if=pflash,format=raw,unit=0,readonly=on,file={}",
            escape(&config.firmware_code.display().to_string())
        ),
    );
    push(
        "-drive",
        format!(
            "if=pflash,format=raw,unit=1,file={}",
            escape(&results.vars().display().to_string())
        ),
    );
    push(
        "-drive",
        format!(
            "if=none,id={DISK_ID},format=qcow2,file={}",
            escape(&results.disk().display().to_string())
        ),
    );
    // The firmware starts the internal disk, and a USB drive only if the disk cannot start.
    push(
        "-device",
        format!("virtio-blk-pci,drive={DISK_ID},bootindex=0"),
    );
    push("-vga", "none".to_owned());
    let gpu = if config.late_graphics {
        standard_vga(config.outputs)
    } else {
        gpu_device(config.arch, config.outputs)
    };
    push("-device", gpu);
    push("-display", "none".to_owned());
    if let Some(head) = config.television {
        push(
            "-vnc",
            format!(
                "unix:{},display={GPU_ID},head={head}",
                escape(&results.television_socket().display().to_string())
            ),
        );
    }
    if config.touch_screen {
        push("-device", "virtio-multitouch-pci".to_owned());
    }
    push("-nic", "none".to_owned());
    if config.cable {
        let server = config.release.map_or_else(String::new, |command| {
            let address = release::ADDRESS;
            format!(",guestfwd=tcp:{address}:443-cmd:{}", escape(command))
        });
        push("-netdev", format!("user,id=cable,restrict=on{server}"));
        push("-device", "virtio-net-pci,netdev=cable,romfile=".to_owned());
    }
    push(
        "-audiodev",
        format!(
            "wav,id=audio0,path={},out.frequency={},out.channels={}",
            escape(&results.sound().display().to_string()),
            sound::SAMPLE_RATE,
            sound::CHANNELS
        ),
    );
    // On QEMU's PCI sound cards PipeWire needs a margin that it adds in virtual machines only.
    // A twin does not look like one, and a third of the sound was silent; USB cards play
    // without gaps.
    push("-device", "qemu-xhci,id=usb".to_owned());
    push("-device", "usb-audio,bus=usb.0,audiodev=audio0".to_owned());
    if config.arch == Arch::Arm64 && config.keyboard {
        push("-device", "virtio-keyboard-pci".to_owned());
    }
    push(
        "-device",
        format!("vhost-vsock-pci,guest-cid={}", config.guest_cid),
    );
    push(
        "-chardev",
        format!(
            "file,id=serial0,path={}",
            escape(&results.serial_log().display().to_string())
        ),
    );
    push("-serial", "chardev:serial0".to_owned());
    if let Some(adapter) = config.bluetooth {
        push(
            "-chardev",
            format!(
                "socket,id=bluetooth,path={}",
                escape(&adapter.display().to_string())
            ),
        );
        push("-serial", "chardev:bluetooth".to_owned());
    }
    push(
        "-qmp",
        format!(
            "unix:{},server=on,wait=off",
            escape(&results.qmp_socket().display().to_string())
        ),
    );
    if config.films {
        push(
            "-qmp",
            format!(
                "unix:{},server=on,wait=off",
                escape(&results.film_socket().display().to_string())
            ),
        );
    }
    push(
        "-virtfs",
        format!(
            "local,path={},mount_tag={RESULTS_MOUNT_TAG},security_model=none,id=results",
            escape(&results.guest().display().to_string())
        ),
    );
    if let Some(payload) = config.payload {
        push(
            "-virtfs",
            format!(
                "local,path={},mount_tag={PAYLOAD_MOUNT_TAG},security_model=none,readonly=on,\
                 id=payload",
                escape(&payload.display().to_string())
            ),
        );
    }
    if let Some(drive) = config.usb_drive {
        push(
            "-drive",
            format!(
                "if=none,id=usb-drive,format=raw,file={}",
                escape(&drive.display().to_string())
            ),
        );
        push(
            "-device",
            "usb-storage,bus=usb.0,drive=usb-drive,removable=on,bootindex=1".to_owned(),
        );
    }
    if let Some(dmi) = config.dmi {
        push(
            "-smbios",
            format!(
                "type=1,manufacturer={},product={},version={}",
                escape(&dmi.sys_vendor),
                escape(&dmi.product_name),
                escape(&dmi.product_version)
            ),
        );
        push(
            "-smbios",
            format!(
                "type=2,manufacturer={},product={}",
                escape(&dmi.board_vendor),
                escape(&dmi.board_name)
            ),
        );
    }
    for credential in config.credentials {
        push(
            "-smbios",
            format!("type=11,value={}", escape(&credential.smbios_value())),
        );
    }
    push(
        "-smbios",
        format!(
            "type=11,value=io.systemd.stub.kernel-cmdline-extra={}",
            escape(config.kernel_cmdline)
        ),
    );
    args
}

/// The virtio GPU as a JSON `-device` value, with every output enabled at its mode.
///
/// The output `name` only sets the EDID monitor name (at most 12 characters); the guest
/// kernel names the connectors `Virtual-1`, `Virtual-2`, ... in this order.
fn gpu_device(arch: Arch, outputs: &[Output]) -> String {
    let heads: Vec<_> = outputs
        .iter()
        .enumerate()
        .map(|(index, output)| {
            json!({
                "name": format!("hearth-{}", index + 1),
                "xres": output.mode.width,
                "yres": output.mode.height,
            })
        })
        .collect();
    json!({
        "driver": match arch {
            Arch::X86_64 => "virtio-vga",
            Arch::Arm64 => "virtio-gpu-pci",
        },
        "id": GPU_ID,
        "max_outputs": outputs.len(),
        "outputs": heads,
    })
    .to_string()
}

/// The standard card of QEMU at the mode of the first output, the only one it has. Its driver,
/// `bochs`, is not in the initrd.
fn standard_vga(outputs: &[Output]) -> String {
    let mode = outputs.first().map(|output| output.mode);
    json!({
        "driver": "VGA",
        "id": GPU_ID,
        "xres": mode.map(|mode| mode.width),
        "yres": mode.map(|mode| mode.height),
    })
    .to_string()
}

/// Escapes a value for a comma-separated QEMU option list.
fn escape(value: &str) -> String {
    value.replace(',', ",,")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::output::parse;

    fn option_values<'a>(args: &'a [String], option: &str) -> Vec<&'a str> {
        args.windows(2)
            .filter(|pair| pair[0] == option)
            .map(|pair| pair[1].as_str())
            .collect()
    }

    #[test]
    fn builds_kvm_command_line() {
        let results = ResultsDir::new("/out/vm/boot".into());
        let outputs = [
            parse("Virtual-1=800x1280:right_side_up"),
            parse("Virtual-2=1920x1080"),
        ];
        let dmi = Dmi {
            sys_vendor: "Valve".to_owned(),
            product_name: "Jupiter".to_owned(),
            product_version: "1".to_owned(),
            board_vendor: "Valve, Inc.".to_owned(),
            board_name: "Jupiter".to_owned(),
        };
        let credentials = [Credential {
            name: "tmpfiles.extra".to_owned(),
            value: "d /run/x 0755 root root -\n".to_owned(),
        }];
        let args = args(&Config {
            arch: Arch::X86_64,
            accel: Accel::Kvm,
            cpu_model: None,
            memory_mib: 2048,
            cpus: 2,
            firmware_code: Path::new("/fw/OVMF_CODE.fd"),
            results: &results,
            payload: Some(Path::new("/out/payload")),
            usb_drive: None,
            bluetooth: None,
            cable: false,
            release: None,
            keyboard: true,
            touch_screen: true,
            dmi: Some(&dmi),
            guest_cid: 1234,
            outputs: &outputs,
            late_graphics: false,
            credentials: &credentials,
            kernel_cmdline: "console=ttyS0 video=Virtual-1:panel_orientation=right_side_up",
            television: Some(1),
            films: true,
            restarts: false,
        });

        assert_eq!(
            args[..7],
            [
                "-machine",
                "q35,smm=on",
                "-accel",
                "kvm",
                "-cpu",
                "host",
                "-no-reboot"
            ]
        );
        assert_eq!(option_values(&args, "-m"), ["2048"]);
        assert_eq!(option_values(&args, "-smp"), ["2"]);
        assert_eq!(
            option_values(&args, "-drive"),
            [
                "if=pflash,format=raw,unit=0,readonly=on,file=/fw/OVMF_CODE.fd",
                "if=pflash,format=raw,unit=1,file=/out/vm/boot/firmware-vars.fd",
                "if=none,id=disk0,format=qcow2,file=/out/vm/boot/disk.qcow2",
            ]
        );
        assert_eq!(
            option_values(&args, "-device"),
            [
                "virtio-blk-pci,drive=disk0,bootindex=0",
                r#"{"driver":"virtio-vga","id":"gpu0","max_outputs":2,"outputs":[{"name":"hearth-1","xres":800,"yres":1280},{"name":"hearth-2","xres":1920,"yres":1080}]}"#,
                "virtio-multitouch-pci",
                "qemu-xhci,id=usb",
                "usb-audio,bus=usb.0,audiodev=audio0",
                "vhost-vsock-pci,guest-cid=1234",
            ]
        );
        assert_eq!(option_values(&args, "-vga"), ["none"]);
        assert_eq!(option_values(&args, "-display"), ["none"]);
        assert_eq!(option_values(&args, "-nic"), ["none"]);
        assert_eq!(
            option_values(&args, "-audiodev"),
            ["wav,id=audio0,path=/out/vm/boot/sound.wav,out.frequency=48000,out.channels=1"]
        );
        assert_eq!(
            option_values(&args, "-chardev"),
            ["file,id=serial0,path=/out/vm/boot/serial.log"]
        );
        assert_eq!(option_values(&args, "-serial"), ["chardev:serial0"]);
        assert_eq!(
            option_values(&args, "-qmp"),
            [
                "unix:/out/vm/boot/qmp.sock,server=on,wait=off",
                "unix:/out/vm/boot/film.sock,server=on,wait=off",
            ]
        );
        assert_eq!(
            option_values(&args, "-vnc"),
            ["unix:/out/vm/boot/television.sock,display=gpu0,head=1"]
        );
        assert_eq!(
            option_values(&args, "-virtfs"),
            [
                "local,path=/out/vm/boot/guest,mount_tag=hearth-results,\
                 security_model=none,id=results",
                "local,path=/out/payload,mount_tag=hearth-payload,\
                 security_model=none,readonly=on,id=payload",
            ]
        );
        assert_eq!(
            option_values(&args, "-smbios"),
            [
                "type=1,manufacturer=Valve,product=Jupiter,version=1",
                "type=2,manufacturer=Valve,, Inc.,product=Jupiter",
                "type=11,value=io.systemd.credential.binary:tmpfiles.extra=\
                 ZCAvcnVuL3ggMDc1NSByb290IHJvb3QgLQo=",
                "type=11,value=io.systemd.stub.kernel-cmdline-extra=\
                 console=ttyS0 video=Virtual-1:panel_orientation=right_side_up",
            ]
        );
    }

    #[test]
    fn tcg_uses_max_cpu_model() {
        let results = ResultsDir::new("/r".into());
        let args = args(&Config {
            arch: Arch::X86_64,
            accel: Accel::Tcg,
            cpu_model: None,
            memory_mib: 1024,
            cpus: 1,
            firmware_code: Path::new("/fw"),
            results: &results,
            payload: None,
            usb_drive: None,
            bluetooth: None,
            cable: true,
            release: Some("serve '/a,b'"),
            keyboard: true,
            touch_screen: false,
            dmi: None,
            guest_cid: 3,
            outputs: &[parse("Virtual-1=1280x800")],
            late_graphics: false,
            credentials: &[],
            kernel_cmdline: "",
            television: None,
            films: false,
            restarts: true,
        });
        assert_eq!(
            args[..6],
            ["-machine", "q35,smm=on", "-accel", "tcg", "-cpu", "max"]
        );
        assert!(!args.iter().any(|arg| arg == "-no-reboot"));
        assert_eq!(option_values(&args, "-d"), ["cpu_reset"]);
        assert_eq!(
            option_values(&args, "-netdev"),
            ["user,id=cable,restrict=on,guestfwd=tcp:10.0.2.100:443-cmd:serve '/a,,b'"]
        );
        assert_eq!(
            option_values(&args, "-device"),
            [
                "virtio-blk-pci,drive=disk0,bootindex=0",
                r#"{"driver":"virtio-vga","id":"gpu0","max_outputs":1,"outputs":[{"name":"hearth-1","xres":1280,"yres":800}]}"#,
                "virtio-net-pci,netdev=cable,romfile=",
                "qemu-xhci,id=usb",
                "usb-audio,bus=usb.0,audiodev=audio0",
                "vhost-vsock-pci,guest-cid=3",
            ]
        );
        assert_eq!(option_values(&args, "-virtfs").len(), 1);
        assert!(
            option_values(&args, "-smbios")
                .iter()
                .all(|value| value.starts_with("type=11,"))
        );
    }

    #[test]
    fn an_arm_machine_has_no_part_of_a_pc() {
        let results = ResultsDir::new("/r".into());
        let args = args(&Config {
            arch: Arch::Arm64,
            accel: Accel::Tcg,
            cpu_model: None,
            memory_mib: 1024,
            cpus: 1,
            firmware_code: Path::new("/fw"),
            results: &results,
            payload: None,
            usb_drive: None,
            bluetooth: None,
            cable: false,
            release: None,
            keyboard: true,
            touch_screen: false,
            dmi: None,
            guest_cid: 3,
            outputs: &[parse("Virtual-1=1280x800")],
            late_graphics: false,
            credentials: &[],
            kernel_cmdline: "",
            television: None,
            films: false,
            restarts: false,
        });
        assert_eq!(
            args[..6],
            ["-machine", "virt", "-accel", "tcg", "-cpu", "cortex-a53"]
        );
        assert!(option_values(&args, "-global").is_empty());
        assert_eq!(
            option_values(&args, "-device"),
            [
                "virtio-blk-pci,drive=disk0,bootindex=0",
                r#"{"driver":"virtio-gpu-pci","id":"gpu0","max_outputs":1,"outputs":[{"name":"hearth-1","xres":1280,"yres":800}]}"#,
                "qemu-xhci,id=usb",
                "usb-audio,bus=usb.0,audiodev=audio0",
                "virtio-keyboard-pci",
                "vhost-vsock-pci,guest-cid=3",
            ]
        );
    }

    #[test]
    fn commas_are_doubled() {
        assert_eq!(escape("a,b,,c"), "a,,b,,,,c");
    }
}
