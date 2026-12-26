//! Guest configuration passed to systemd through SMBIOS credentials.

use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::json;
use vsock::VMADDR_CID_HOST;

use super::output::Output;
use super::release;
use super::scenario::{
    COMPOSITOR_UNIT, CONFIRM_UNIT, CONSOLES, DATA_IDENTIFIER, DATA_INTACT, DATA_LOST, DATA_UNIT,
    DATA_WRITTEN, FAILURE_UNIT, GAMEPAD_UNIT, GAMES_CHECK_IDENTIFIER, GAMES_CHECK_UNIT,
    INSTALLED_UNIT, MEDIUM_UNIT, Machine, RECOVERY_UNIT, ROUND_TRIPS, SERVICES_UNIT, SHELL_UNIT,
    Scenario, VERSION_IDENTIFIER, VERSION_UNIT, WIRELESS_UNIT,
};
use crate::arch::Arch;

/// 9p mount tag of the results share exported by QEMU.
pub const RESULTS_MOUNT_TAG: &str = "hearth-results";

/// The mounts of the shares wait until the transport of 9p is loaded: while udev loads it, the
/// kernel already takes a mount, but knows none of the shares.
const RESULTS_MOUNT_UNIT: &str = "\
[Unit]
Description=Hearth VM test results share
ConditionPathExists=!/etc/initrd-release
Wants=modprobe@9pnet_virtio.service
After=modprobe@9pnet_virtio.service

[Mount]
What=hearth-results
Where=/run/hearthvm
Type=9p
Options=trans=virtio,version=9p2000.L,msize=262144
";

/// Guest unit that exports the core dumps when the VM shuts down.
const RESULTS_SERVICE: &str = "hearth-vm-results.service";

/// No `ExecStart=`: systemd.service(5) allows that for `Type=oneshot` with
/// `RemainAfterExit=yes` and an `ExecStop=`.
const RESULTS_SERVICE_UNIT: &str = "\
[Unit]
Description=Export core dumps to the VM test host
# systemd.wants= on the kernel command line also applies in the initrd.
ConditionPathExists=!/etc/initrd-release
RequiresMountsFor=/run/hearthvm /var/lib/systemd/coredump

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStop=-/usr/bin/cp --recursive --no-preserve=ownership /var/lib/systemd/coredump /run/hearthvm/
";

/// Guest unit that writes the state of the kernel to the journal each time the compositor
/// reports a frame that did not reach its output: the interrupts and the time of each CPU, its
/// timers and what it runs, and the blocked tasks. The interrupts are read again a second after
/// the rest: next to the timers due, they tell whether a CPU still takes its timer interrupt.
pub const LATE_FRAMES_SERVICE: &str = "hearth-vm-late-frames.service";

const LATE_FRAMES_SERVICE_UNIT: &str = "\
[Unit]
Description=Report the state of the kernel when a frame is late
# systemd.wants= on the kernel command line also applies in the initrd.
ConditionPathExists=!/etc/initrd-release

[Service]
ExecStart=/usr/bin/sh -c '\
journalctl --follow --lines=0 --output=cat _COMM=hearth-composit | \
while read -r line; do \
case \"$$line\" in *\"has not reached its output\"*) \
cat /proc/interrupts /proc/stat; \
for key in q w l; do echo $$key > /proc/sysrq-trigger; done; \
sleep 1; cat /proc/interrupts;; \
esac; done'
";

/// User unit of the scenarios that break the compositor from outside.
const CRASH_SERVICE: &str = "hearth-vm-crash.service";

/// The compositor is aborted, or stopped so that it misses its watchdog, once the shell is
/// ready on it; in the early crash scenario, as soon as the compositor itself is ready,
/// while the shell starts.
fn crash_unit(scenario: Scenario) -> String {
    let units = match scenario {
        Scenario::EarlyCrash => "hearth-compositor.service",
        _ => "hearth-compositor.service hearth-shell.service",
    };
    let signal = match scenario {
        Scenario::Hang => "SIGSTOP",
        _ => "SIGABRT",
    };
    format!(
        "\
[Unit]
Description=Break the compositor (VM {} scenario)
After={units}
Requisite={units}

[Service]
Type=oneshot
ExecStart=/usr/bin/systemctl --user kill --kill-whom=main --signal={signal} hearth-compositor.service
",
        scenario
    )
}

/// System unit of the boot failure scenarios: a boot step that fails, in the initrd
/// or after it, and starts emergency mode as a failed file system does.
fn failure_unit(scenario: Scenario) -> String {
    let (stage, condition) = if scenario == Scenario::InitrdFailure {
        ("in the initrd", "/etc/initrd-release")
    } else {
        ("after the initrd", "!/etc/initrd-release")
    };
    format!(
        "\
[Unit]
Description=Fail boot {stage} (VM {} scenario)
ConditionPathExists={condition}
OnFailure=emergency.target
OnFailureJobMode=replace-irreversibly

[Service]
Type=oneshot
ExecStart=/usr/bin/false
",
        scenario
    )
}

/// File system label of the USB drive that a scenario plugs in.
pub const USB_DRIVE_LABEL: &str = "HEARTHUSB";

/// 9p mount tag of the read-only payload share exported by QEMU.
pub const PAYLOAD_MOUNT_TAG: &str = "hearth-payload";

/// File the games scenario expects in the payload: the `hearth-games` systemd checks,
/// built from the same Arch snapshot as the image.
pub const GAMES_CHECK_BINARY: &str = "hearth-games-systemd";

/// The Windows test game, which it expects there too.
const WINDOWS_GAME: &str = "windows/Hearth Test/hearth-test.exe";

/// The installer of that game, which the Windows game scenario expects.
const WINDOWS_INSTALLER: &str = "windows-installer/Hearth Test Setup.msi";

/// The driver those scenarios expect besides: Vulkan on the processor, for Direct3D, from the
/// same Arch snapshot as the image, which has drivers for graphics processors only.
const VULKAN_DRIVER: &str = "libvulkan_lvp.so";

/// Files the controller scenario expects in the payload: the virtual gamepad, built from
/// the same Arch snapshot as the image, and the recording it replays.
const GAMEPAD_BINARY: &str = "hearth-test-gamepad";
const GAMEPAD_RECORDING: &str = "every-control.rec";

/// Files the scenarios that play a game expect in the payload besides the virtual
/// gamepad: the recording played in a loop, the tool that imports games into the
/// library, built like the gamepad, and the games to import.
const PLAY_RECORDING: &str = "play.rec";
const LIBRARY_BINARY: &str = "hearth-test-library";
const TEST_ROM: &str = "games/hearth-test.gba";
/// The drive of the import scenario: the same ROM with its cover, a package, and a
/// damaged one.
const IMPORTED_ROM: &str = "import/hearth-test.gba";
const IMPORTED_COVER: &str = "import/hearth-test.png";
const IMPORTED_PACKAGE: &str = "import/packaged.hearth";
const DAMAGED_PACKAGE: &str = "import/damaged.hearth";

const TWO_SCREEN_TEST_ROM: &str = "two-screens/hearth-test.nds";
const FIRST_TEST_DISC: &str = "two-discs/hearth-test (Disc 1).chd";
const SECOND_TEST_DISC: &str = "two-discs/hearth-test (Disc 2).chd";
const GAME_GEAR_ROM: &str = "several-consoles/Game Gear.gg";
const MASTER_SYSTEM_ROM: &str = "several-consoles/Master System.sms";
const HEAVY_GAME: &str = "machine-fit/heavy.cso";
const REFUSED_GAME: &str = "machine-fit/refused.3ds";

/// Folders of the payload that hold the games to import, and those of the import, two
/// screens, two discs, several consoles, machine fit and Windows game scenarios.
const PAYLOAD_GAMES: &str = "games";
const PAYLOAD_IMPORT: &str = "import";
const PAYLOAD_TWO_SCREENS: &str = "two-screens";
const PAYLOAD_TWO_DISCS: &str = "two-discs";
const PAYLOAD_SEVERAL_CONSOLES: &str = "several-consoles";
const PAYLOAD_MACHINE_FIT: &str = "machine-fit";
const PAYLOAD_WINDOWS_INSTALLER: &str = "windows-installer";

/// Files the wireless scenario expects in the payload besides the access point's tools and
/// settings: the checks, built like the gamepad, and for the host the Bluetooth devices with
/// the library they run on.
const RADIOS_BINARY: &str = "radios/hearth-test-radios";
pub const RADIOS_BLUETOOTH: &str = "radios/bluetooth.py";
pub const RADIOS_BUMBLE: &str = "radios/bumble.whl";

/// Seconds of play in the play scenario, and with both outputs in the two screens scenario.
pub const PLAY_SECONDS: u32 = 600;

/// The files `scenario` needs in the payload; a scenario that needs none takes no
/// payload.
pub fn payload_files(scenario: Scenario) -> &'static [&'static str] {
    match scenario {
        Scenario::Games => &[GAMES_CHECK_BINARY, WINDOWS_GAME, VULKAN_DRIVER],
        Scenario::Controller => &[GAMEPAD_BINARY, GAMEPAD_RECORDING],
        Scenario::Update
        | Scenario::OnlineUpdate
        | Scenario::Rollback
        | Scenario::PowerCuts
        | Scenario::Install
        | Scenario::FactoryReset
        | Scenario::Recovery => &[GAMEPAD_BINARY],
        Scenario::Wireless => &[
            RADIOS_BINARY,
            RADIOS_BLUETOOTH,
            RADIOS_BUMBLE,
            "radios/hostapd.conf",
            "radios/udhcpd.conf",
            "radios/dnsd.conf",
            "radios/hostapd",
            "radios/iw",
            "radios/busybox",
            "radios/btattach",
        ],
        Scenario::Play
        | Scenario::RoundTrips
        | Scenario::ShellKilled
        | Scenario::Profiles
        | Scenario::InputPlumberKilled => {
            &[GAMEPAD_BINARY, PLAY_RECORDING, LIBRARY_BINARY, TEST_ROM]
        }
        Scenario::TwoScreens => &[
            GAMEPAD_BINARY,
            PLAY_RECORDING,
            LIBRARY_BINARY,
            TWO_SCREEN_TEST_ROM,
        ],
        Scenario::Import => &[
            GAMEPAD_BINARY,
            PLAY_RECORDING,
            IMPORTED_ROM,
            IMPORTED_COVER,
            IMPORTED_PACKAGE,
            DAMAGED_PACKAGE,
        ],
        Scenario::GamesDrive => &[GAMEPAD_BINARY, PLAY_RECORDING, TEST_ROM],
        Scenario::WindowsGame => &[
            GAMEPAD_BINARY,
            PLAY_RECORDING,
            WINDOWS_INSTALLER,
            VULKAN_DRIVER,
        ],
        Scenario::TwoDiscs => &[GAMEPAD_BINARY, FIRST_TEST_DISC, SECOND_TEST_DISC],
        Scenario::SeveralConsoles => &[GAMEPAD_BINARY, GAME_GEAR_ROM, MASTER_SYSTEM_ROM],
        Scenario::MachineFit => &[GAMEPAD_BINARY, HEAVY_GAME, REFUSED_GAME],
        Scenario::Boot
        | Scenario::Services
        | Scenario::Crash
        | Scenario::EarlyCrash
        | Scenario::Hang
        | Scenario::InitrdFailure
        | Scenario::SystemFailure
        | Scenario::Rescue
        | Scenario::DamagedSystem
        | Scenario::AlteredKernel
        | Scenario::NoSession
        | Scenario::SelfTest => &[],
    }
}

/// The folder of the payload that holds the games `scenario` imports.
pub fn games_folder(scenario: Scenario) -> &'static str {
    match scenario {
        Scenario::TwoScreens => PAYLOAD_TWO_SCREENS,
        Scenario::TwoDiscs => PAYLOAD_TWO_DISCS,
        Scenario::SeveralConsoles => PAYLOAD_SEVERAL_CONSOLES,
        Scenario::MachineFit => PAYLOAD_MACHINE_FIT,
        Scenario::WindowsGame => PAYLOAD_WINDOWS_INSTALLER,
        Scenario::Import => PAYLOAD_IMPORT,
        _ => PAYLOAD_GAMES,
    }
}

const PAYLOAD_MOUNT_UNIT: &str = "\
[Unit]
Description=Hearth VM test payload share
ConditionPathExists=!/etc/initrd-release
Wants=modprobe@9pnet_virtio.service
After=modprobe@9pnet_virtio.service

[Mount]
What=hearth-payload
Where=/run/payload
Type=9p
Options=ro,trans=virtio,version=9p2000.L,msize=262144
";

/// Where the guest runs the checks from, on its root partition: the checks start themselves
/// as the engine of game units, which see `/run`, where the payload is, and `/var` empty.
const GAMES_CHECK_PATH: &str = "/srv/hearth-vm/hearth-games-systemd";

/// Guest unit that installs the checks at [`GAMES_CHECK_PATH`] before the session starts.
const PAYLOAD_SERVICE: &str = "hearth-vm-payload.service";

fn payload_service_unit() -> String {
    format!(
        "\
[Unit]
Description=Install the game unit checks from the VM test payload
ConditionPathExists=!/etc/initrd-release
RequiresMountsFor=/run/payload
Before=hearth-session.service

[Service]
Type=oneshot
ExecStart=/usr/bin/install -D --mode=0755 /run/payload/{GAMES_CHECK_BINARY} {GAMES_CHECK_PATH}
"
    )
}

/// Guest unit that installs [`VULKAN_DRIVER`] where games see it, before the session starts.
const VULKAN_SERVICE: &str = "hearth-vm-vulkan.service";

/// Where the driver is installed, and where Vulkan's loader is told of it.
const VULKAN_DRIVER_PATH: &str = "/srv/hearth-vm/libvulkan_lvp.so";
const VULKAN_DRIVER_MANIFEST: &str = "/etc/vulkan/icd.d/hearth-vm.json";

fn vulkan_service_unit() -> String {
    format!(
        "\
[Unit]
Description=Install the Vulkan driver of the VM test payload
ConditionPathExists=!/etc/initrd-release
RequiresMountsFor=/run/payload
Before=hearth-session.service

[Service]
Type=oneshot
ExecStart=/usr/bin/install -D --mode=0644 /run/payload/{VULKAN_DRIVER} {VULKAN_DRIVER_PATH}
"
    )
}

/// tmpfiles.d line that tells Vulkan's loader of the driver.
fn vulkan_manifest_tmpfiles() -> String {
    let manifest = json!({
        "file_format_version": "1.0.1",
        "ICD": { "library_path": VULKAN_DRIVER_PATH, "api_version": "1.4.0" },
    });
    file(VULKAN_DRIVER_MANIFEST, &manifest.to_string())
}

/// System unit that imports the payload's games into the player's library, as the
/// player, before the session starts.
const LIBRARY_SERVICE: &str = "hearth-vm-library.service";

fn library_unit(scenario: Scenario) -> String {
    let games = games_folder(scenario);
    format!(
        "\
[Unit]
Description=Import the VM test payload's games into the library
ConditionPathExists=!/etc/initrd-release
RequiresMountsFor=/run/payload /var/lib/hearth
Before=hearth-session.service

[Service]
Type=oneshot
User=hearth
ExecStart=/run/payload/{LIBRARY_BINARY} /run/payload/{games}
"
    )
}

/// System unit that exports the player's saves and library when the VM shuts down, in the scenarios
/// that play. The game runs under the player's user manager, so the unit starts before
/// that manager and stops after it, once the game has written its save.
const SAVES_SERVICE: &str = "hearth-vm-saves.service";

const SAVES_SERVICE_UNIT: &str = "\
[Unit]
Description=Export the player's saves and library to the VM test host
ConditionPathExists=!/etc/initrd-release
RequiresMountsFor=/run/hearthvm /var/lib/hearth
Before=hearth-session.service user@1000.service

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStop=/usr/bin/cp --recursive --no-preserve=ownership /var/lib/hearth/saves /var/lib/hearth/library /run/hearthvm/
";

/// System unit of the scenarios that use a gamepad: plugs a USB gamepad into a virtual host
/// controller of the guest and replays a recording through it or drives the console with it.
/// The gamepad stays plugged in once that is done: like the saves' unit, this one starts before
/// the player's user manager and stops after it. Unplugged while the console stops, it would
/// make the compositor set an intercept mode that InputPlumber refuses without polkit. An
/// update is applied in every boot until the new version starts, but once in rollback.
fn gamepad_unit(scenario: Scenario, machine: Machine<'_>) -> String {
    let mut options = String::new();
    if machine.controllers > 0 {
        options.push_str("--handheld ");
    }
    if machine.emulated {
        options.push_str("--emulated ");
    }
    let mode = match scenario {
        Scenario::Play => format!("play /run/payload/{PLAY_RECORDING} --seconds {PLAY_SECONDS}"),
        Scenario::TwoScreens => {
            format!("two-screens /run/payload/{PLAY_RECORDING} --seconds {PLAY_SECONDS}")
        }
        Scenario::RoundTrips => {
            format!("round-trips /run/payload/{PLAY_RECORDING} --count {ROUND_TRIPS}")
        }
        Scenario::ShellKilled => format!("kill-shell /run/payload/{PLAY_RECORDING}"),
        Scenario::Import => format!("import /run/payload/{PLAY_RECORDING}"),
        Scenario::GamesDrive => format!("games-drive /run/payload/{PLAY_RECORDING}"),
        Scenario::WindowsGame => format!("windows-game /run/payload/{PLAY_RECORDING}"),
        Scenario::TwoDiscs => "two-discs".to_owned(),
        Scenario::SeveralConsoles => {
            let names = CONSOLES.map(|console| console.first_picture);
            format!("several-consoles {}", names.join(" "))
        }
        Scenario::MachineFit => "machine-fit".to_owned(),
        Scenario::Profiles => format!("profiles /run/payload/{PLAY_RECORDING}"),
        Scenario::Update | Scenario::Rollback => "update --pictured".to_owned(),
        Scenario::OnlineUpdate => "update --online --pictured".to_owned(),
        // A picture would need the connection to QEMU that an armed cut holds.
        Scenario::PowerCuts => "update".to_owned(),
        Scenario::Install => "install".to_owned(),
        Scenario::FactoryReset => "factory-reset".to_owned(),
        Scenario::Recovery => "recover".to_owned(),
        Scenario::InputPlumberKilled => {
            format!("kill-input-plumber /run/payload/{PLAY_RECORDING}")
        }
        _ => format!("replay /run/payload/{GAMEPAD_RECORDING}"),
    };
    let (condition, before) = match scenario {
        Scenario::Update | Scenario::OnlineUpdate | Scenario::PowerCuts => {
            (format!("ConditionPathExists=!{ON_TRIAL}\n"), String::new())
        }
        Scenario::Install => (format!("{ON_THE_MEDIUM}\n"), String::new()),
        Scenario::Rollback => (
            format!("ConditionPathExists=!{UPDATE_APPLIED}\n"),
            format!("ExecStartPre=/usr/bin/touch {UPDATE_APPLIED}\n"),
        ),
        _ => (String::new(), String::new()),
    };
    format!(
        "\
[Unit]
Description=Drive the console with a USB gamepad (VM {} scenario)
ConditionPathExists=!/etc/initrd-release
{condition}RequiresMountsFor=/run/hearthvm /run/payload /sys/kernel/config
Before=hearth-session.service user@1000.service

[Service]
Type=exec
ExecStartPre=/usr/bin/modprobe --all usbip-vudc vhci-hcd libcomposite usb_f_fs
{before}ExecStart=/run/payload/{GAMEPAD_BINARY} {options}{mode}
",
        scenario
    )
}

/// System unit of the services scenario: a sound card with speakers and a headphone jack, before
/// the session starts. It is the kernel's loopback card, with the controls that tell the sound
/// server of both.
const SOUND_CARD_SERVICE: &str = "hearth-vm-sound-card.service";

/// The controls, as `alsactl` saves them, and where the guest finds them.
const SOUND_CARD_CONTROLS: &str = include_str!("../../../tests/sound-card/headphones.state");
const SOUND_CARD_CONTROLS_PATH: &str = "/run/hearth-vm-sound-card.state";

fn sound_card_unit() -> String {
    format!(
        "\
[Unit]
Description=Sound card with a headphone jack (VM services scenario)
ConditionPathExists=!/etc/initrd-release
Before=hearth-session.service

[Service]
Type=oneshot
ExecStart=/usr/bin/modprobe snd-aloop
ExecStart=/usr/bin/alsactl --no-ucm --no-init-fallback --file {SOUND_CARD_CONTROLS_PATH} restore Loopback
"
    )
}

/// Commands of a user unit that wait for the sound card to play through its speakers, then for
/// headphones to take the sound once plugged in, and give it back once unplugged. The image has
/// no grep.
fn use_headphones() -> String {
    let wait_for = |route: &str| {
        format!(
            "ExecStart=/usr/bin/timeout 30 sh -c 'until case $$(pw-cli enum-params alsa_card.platform-snd_aloop.0 Route) in *analog-output-{route}*) ;; *) false ;; esac; do sleep 0.2; done'\n"
        )
    };
    let jack = |plugged: &str| {
        format!(
            "ExecStart=/usr/bin/amixer --quiet --card Loopback cset \"iface=CARD,name='Headphone Jack'\" {plugged}\n"
        )
    };
    [
        wait_for("speaker"),
        jack("on"),
        wait_for("headphones"),
        jack("off"),
        wait_for("speaker"),
    ]
    .concat()
}

/// User unit of the services scenario: does, as the shell will, what the player's session
/// may do without a prompt, and checks that a USB drive cannot be mounted writable. The
/// shell mounts the drive as soon as it sees it: the unit checks that mount, then ends it,
/// once the shell no longer reads the drive, to ask for its own. Last, headphones are plugged
/// in and out.
///
/// systemd would expand `$`, so the shell's own are written `$$`.
fn services_unit() -> String {
    let drive = format!("/dev/disk/by-label/{USB_DRIVE_LABEL}");
    let device_unit = format!("dev-disk-by\\x2dlabel-{USB_DRIVE_LABEL}.device");
    let read_only = format!(
        "/usr/bin/findmnt --source LABEL={USB_DRIVE_LABEL} --options ro,+nosuid,+nodev,+noexec"
    );
    let wait_for_the_mount = wait_for_the_mount();
    let use_headphones = use_headphones();
    format!(
        "\
[Unit]
Description=Use system services as the player's session (VM services scenario)
After=hearth-shell.service {device_unit}
Requisite=hearth-shell.service
Wants={device_unit}

[Service]
Type=oneshot
ExecStart=/usr/bin/timedatectl --no-ask-password set-timezone Europe/Paris
ExecStart=/usr/bin/localectl --no-ask-password set-locale LANG=fr_FR.UTF-8
{wait_for_the_mount}ExecStart={read_only}
ExecStart=/usr/bin/timeout 30 sh -c 'until udisksctl unmount --no-user-interaction --block-device {drive}; do sleep 0.2; done'
ExecStart=/usr/bin/sh -c 'if out=$$(udisksctl mount --no-user-interaction --block-device {drive} --options rw 2>&1); then exit 1; fi; case $$out in *\"not allowed\"*) ;; *) echo \"$$out\" >&2; exit 1;; esac'
ExecStart=/usr/bin/udisksctl mount --no-user-interaction --block-device {drive}
ExecStart={read_only}
{use_headphones}"
    )
}

/// Command of a user unit that waits until the shell mounted the USB drive.
fn wait_for_the_mount() -> String {
    format!(
        "\
ExecStart=/usr/bin/timeout 30 sh -c 'until findmnt --source LABEL={USB_DRIVE_LABEL} >/dev/null; do sleep 0.2; done'
"
    )
}

/// The shell's record of the first boot.
const FIRST_BOOT_RECORD: &str = "/var/lib/hearth/first-boot.toml";

/// Condition of the units of the install scenario that belong to the medium.
const ON_THE_MEDIUM: &str = "ConditionKernelCommandLine=hearth.installer";

/// User unit of the install scenario on the medium: the installer refuses the medium itself.
fn medium_unit() -> String {
    format!(
        "\
[Unit]
Description=Check that the installer refuses its medium (VM install scenario)
{ON_THE_MEDIUM}

[Service]
Type=oneshot
ExecStart=/usr/bin/sh -c 'test -b /dev/sda && test ! -e /dev/hearth/install/sda && case $$(systemctl --no-ask-password start hearth-install@sda.service 2>&1) in *\"Assertion failed\"*) ;; *) exit 1 ;; esac'
"
    )
}

/// User unit of the install scenario on the installed system: it speaks the language chosen
/// in the installer, which its first boot does not ask again, in a file that the player's
/// session owns, and `/usr` with its hash tree comes from the internal disk
/// although the USB drive holds the same.
fn installed_unit() -> String {
    // The image has no grep.
    let holds_line = |line: &str, file: &str| {
        format!(
            "/usr/bin/sh -c 'while read -r line; do test \"$$line\" = \"$$1\" && exit; done <\"$$2\"; \
             exit 1' sh '{line}' {file}"
        )
    };
    let language_chosen = holds_line("completed = \"language\"", FIRST_BOOT_RECORD);
    let in_french = holds_line("LANG=fr_FR.UTF-8", "/etc/locale.conf");
    let [[verity, system], _] = Arch::HOST.slots();
    format!(
        "\
[Unit]
Description=Check the state of the installed system (VM install scenario)
ConditionKernelCommandLine=!hearth.installer

[Service]
Type=oneshot
ExecStart=/usr/bin/test -O {FIRST_BOOT_RECORD}
ExecStart={language_chosen}
ExecStart={in_french}
ExecStart=/usr/bin/test -e /sys/block/dm-0/slaves/vda{verity} -a -e /sys/block/dm-0/slaves/vda{system}
"
    )
}

/// System unit of the wireless scenario: an access point on the second of two simulated
/// Wi-Fi radios, in a network namespace of its own, so that the console reaches it only
/// over the air. It gives addresses, and the time under the name of the console's server.
const ACCESS_POINT_SERVICE: &str = "hearth-vm-access-point.service";

const ACCESS_POINT_SERVICE_UNIT: &str = "\
[Unit]
Description=Wi-Fi networks in range (VM wireless scenario)
ConditionPathExists=!/etc/initrd-release
RequiresMountsFor=/run/payload

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/bin/modprobe mac80211_hwsim radios=2
ExecStart=/usr/bin/ip netns add hearth-vm-air
ExecStart=/run/payload/radios/iw phy phy1 set netns name hearth-vm-air
ExecStart=/usr/bin/ip -n hearth-vm-air link add br0 type bridge
ExecStart=/usr/bin/ip -n hearth-vm-air address add 10.90.0.1/24 dev br0
ExecStart=/usr/bin/ip -n hearth-vm-air link set br0 up
# It gives the time that the clock has now, an hour ahead, whatever the checks do to the
# clock after.
ExecStart=/usr/bin/sh -c 'ip netns exec hearth-vm-air /run/payload/radios/hearth-test-radios time-server &'
# hostapd derives the addresses of its three networks from this one, which NetworkManager
# may have changed.
ExecStart=/usr/bin/ip -n hearth-vm-air link set wlan1 address 02:00:00:00:01:00
# NetworkManager turns every radio of the machine off with the Wi-Fi, this one too.
ExecStart=/usr/bin/sh -c 'until systemctl --quiet is-active NetworkManager.service && [ \"$$(busctl get-property org.freedesktop.NetworkManager /org/freedesktop/NetworkManager org.freedesktop.NetworkManager WirelessEnabled)\" = \"b true\" ]; do sleep 0.2; done'
ExecStart=/usr/bin/ip netns exec hearth-vm-air /run/payload/radios/hostapd -B /run/payload/radios/hostapd.conf
ExecStart=/usr/bin/ip netns exec hearth-vm-air /run/payload/radios/busybox udhcpd /run/payload/radios/udhcpd.conf
ExecStart=/usr/bin/ip netns exec hearth-vm-air /run/payload/radios/busybox dnsd -d -c /run/payload/radios/dnsd.conf
";

/// System units of the wireless scenario: restart NetworkManager when the player's session,
/// which may not, asks for it with a file.
const NETWORK_RESTART: &str = "hearth-vm-network-restart";

const NETWORK_RESTART_PATH_UNIT: &str = "\
[Unit]
Description=Wait for a request to restart NetworkManager (VM wireless scenario)
ConditionPathExists=!/etc/initrd-release

[Path]
PathExists=/run/hearth/vm-restart-network
";

const NETWORK_RESTART_SERVICE_UNIT: &str = "\
[Unit]
Description=Restart NetworkManager (VM wireless scenario)

[Service]
Type=oneshot
ExecStart=/usr/bin/rm /run/hearth/vm-restart-network
ExecStart=/usr/bin/systemctl restart NetworkManager.service
";

/// System unit of the wireless scenario: the Bluetooth adapter that `bluetooth.py` emulates on
/// the host, behind a USB serial converter.
const ADAPTER_SERVICE: &str = "hearth-vm-bluetooth-adapter.service";

const ADAPTER_SERVICE_UNIT: &str = "\
[Unit]
Description=Bluetooth adapter behind a USB serial converter (VM wireless scenario)
ConditionPathExists=!/etc/initrd-release
RequiresMountsFor=/run/payload

[Service]
Type=exec
ExecStartPre=/usr/bin/udevadm wait --timeout=60 /dev/ttyUSB0
ExecStart=/run/payload/radios/btattach --bredr /dev/ttyUSB0 --protocol h4 --speed 115200
";

/// Drop-in of the network services in the wireless scenario: they start only once the
/// compositor listens, so a session that waited for one of them would never start.
/// The drop-ins also apply in the initrd, which must not start them either.
const LATE_NETWORK_DROPIN: &str = "\
[Service]
ExecStartPre=+/usr/bin/sh -c 'until [ -S /run/user/1000/wayland-hearth ]; do sleep 0.2; done'
";

/// User unit of the wireless scenario: drives the networks as the shell does, and pairs headphones.
fn wireless_unit() -> String {
    format!(
        "\
[Unit]
Description=Use a cable, Wi-Fi networks and headphones as the player's session (VM wireless scenario)
After=hearth-compositor.service
Requisite=hearth-compositor.service

[Service]
Type=oneshot
TimeoutStartSec=infinity
ExecStart=/run/payload/{RADIOS_BINARY}
"
    )
}

/// Set by systemd-boot when it starts a version that is on trial.
const ON_TRIAL: &str =
    "/sys/firmware/efi/efivars/LoaderBootCountPath-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f";

/// The condition of a boot that did not carry out a factory reset.
const NOT_RESET: &str = "!/run/systemd/factory-reset-complete";

/// File among the player's data that tells that the update was applied, or is about to be.
const UPDATE_APPLIED: &str = "/var/lib/hearth/.vm-update-applied";

const WRITE_UPDATE_UNIT: &str = "hearth-vm-write-update.service";

/// User unit of the factory reset scenario, which the gamepad's drive starts: starts the
/// update that the shell found on the USB drive, and says once it writes to the free slot.
fn write_update_unit() -> String {
    // The system partition that is not running on a disk that was never updated.
    let [_, [_, free_slot]] = Arch::HOST.slots();
    format!(
        "\
[Unit]
Description=Write the update on the USB drive (VM factory reset scenario)

[Service]
Type=oneshot
TimeoutStartSec=90
SyslogIdentifier=hearth-vm-write-update
ExecStart=/usr/bin/sh -c 'free=$$(lsblk -no PARTTYPE /dev/vda{free_slot}); test -n \"$$free\" || exit 1; updatectl --no-ask-password update & until [ \"$$(lsblk -no PARTTYPE /dev/vda{free_slot})\" != \"$$free\" ]; do sleep 0.1; done; echo update being written; wait'
"
    )
}

/// User unit of the scenarios that follow the player's data: writes a file among it if there
/// is none, and checks it otherwise, before the shell shows the home from which the gamepad
/// starts.
fn data_unit() -> String {
    format!(
        "\
[Unit]
Description=Check the player's data (VM scenarios)
Before=hearth-shell.service

[Service]
Type=oneshot
WorkingDirectory=/var/lib/hearth
SyslogIdentifier={DATA_IDENTIFIER}
ExecStart=/usr/bin/sh -c 'if [ -e .vm-data ]; then sha256sum --quiet --check .vm-data.sum && echo {DATA_INTACT} || echo {DATA_LOST}; else head --bytes=16M /dev/urandom >.vm-data && sha256sum .vm-data >.vm-data.sum && sync && echo {DATA_WRITTEN}; fi'
"
    )
}

/// System unit of the update scenarios that logs the version of the system. What an update cut
/// short left on the boot partition stands in its place, which no scenario expects.
fn version_unit() -> String {
    format!(
        "\
[Unit]
Description=Log the version of the system (VM update scenarios)
ConditionPathExists=!/etc/initrd-release

[Service]
Type=oneshot
SyslogIdentifier={VERSION_IDENTIFIER}
ExecStart=/usr/bin/sh -c '. /usr/lib/os-release; set -- /boot/FSCK*; if [ -e \"$$1\" ]; then echo \"$$1 is left\"; else echo $$IMAGE_VERSION; fi'
"
    )
}

/// System unit of the online update scenario: adds the server of the harness to the hosts
/// and its certificate to the authorities of the image, whose own files stay as they are.
const RELEASE_SERVICE: &str = "hearth-vm-release.service";
const RELEASE_CERTIFICATE: &str = "/run/hearth-vm-release.crt";

fn release_unit() -> String {
    let added = |line: &str, to: &str| {
        let whole = format!("/run/hearth-vm-{}", to.rsplit('/').next().unwrap_or(to));
        format!(
            "ExecStart=/usr/bin/sh -c '{{ cat {to} && {line}; }} >{whole}'\n\
             ExecStart=/usr/bin/mount --bind {whole} {to}\n"
        )
    };
    let hosts = added(
        &format!("echo {} {}", release::ADDRESS, release::HOST),
        "/etc/hosts",
    );
    let authorities = added(
        &format!("cat {RELEASE_CERTIFICATE}"),
        "/etc/ssl/certs/ca-certificates.crt",
    );
    format!(
        "\
[Unit]
Description=Answer for the server of the releases (VM online update scenario)
ConditionPathExists=!/etc/initrd-release
After=systemd-tmpfiles-setup.service
Before=display-manager.service

[Service]
Type=oneshot
RemainAfterExit=yes
{hosts}{authorities}"
    )
}

/// System unit of the update scenario: empties the kernel image of the first update as the
/// guest restarts, which is what a power cut right after the update leaves: systemd-sysupdate
/// renames the file last, and Linux writes the size of a renamed file later on this file
/// system.
const LOSE_UPDATE_SERVICE: &str = "hearth-vm-lose-update.service";

fn lose_update_unit() -> String {
    format!(
        "\
[Unit]
Description=Lose the first update (VM update scenario)
ConditionPathExists=!/etc/initrd-release
ConditionPathExists=!{UPDATE_LOST}
# Not RequiresMountsFor=: the automount expires, and would stop this unit with it.
After=boot.automount boot.mount

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/bin/true
ExecStop=/usr/bin/sh -c 'for kernel in /boot/EFI/Linux/hearth_*+3*.efi; do [ -s \"$$kernel\" ] && truncate --size=0 \"$$kernel\" && touch {UPDATE_LOST}; done'
"
    )
}

/// File that tells that the first update was lost.
const UPDATE_LOST: &str = "/var/lib/hearth/.vm-update-lost";

/// System unit that leaves the shell without a graphics driver, so that it starts and ends
/// before its first frame: while the version is on trial in the rollback scenario, until the
/// factory reset in the recovery one.
const BREAK_SHELL_SERVICE: &str = "hearth-vm-break-shell.service";

/// Drop-in that leaves a program without a graphics driver.
const NO_GRAPHICS: &str = "[Service]\nEnvironment=__EGL_VENDOR_LIBRARY_DIRS=/nonexistent\n";

fn break_shell_unit(scenario: Scenario) -> String {
    let condition = if scenario == Scenario::Rollback {
        ON_TRIAL
    } else {
        NOT_RESET
    };
    let drop_in = NO_GRAPHICS.escape_default();
    format!(
        "\
[Unit]
Description=Keep the shell from drawing (VM {scenario} scenario)
ConditionPathExists=!/etc/initrd-release
ConditionPathExists={condition}
After=systemd-factory-reset-complete.service
Before=hearth-session.service

[Service]
Type=oneshot
ExecStart=/usr/bin/mkdir --parents /run/systemd/user/hearth-shell.service.d
ExecStart=/usr/bin/sh -c 'printf \"{drop_in}\" > /run/systemd/user/hearth-shell.service.d/50-vm.conf'
"
    )
}

/// User unit of the games scenario: runs the checks against the compositor once it is
/// ready, with the player's data directory as the one game units must not see.
fn games_check_unit() -> String {
    format!(
        "\
[Unit]
Description=Check game units against the compositor (VM games scenario)
After=hearth-compositor.service
Requisite=hearth-compositor.service

[Service]
Type=oneshot
SyslogIdentifier={GAMES_CHECK_IDENTIFIER}
ExecStart={GAMES_CHECK_PATH} run --windows-game \"/run/payload/{WINDOWS_GAME}\" /var/lib/hearth
"
    )
}

/// Directory of runtime user units, searched by every user service manager.
const RUNTIME_USER_UNITS: &str = "/run/systemd/user";

/// A systemd credential delivered as an SMBIOS type 11 string.
#[derive(Debug, PartialEq, Eq)]
pub struct Credential {
    pub name: String,
    pub value: String,
}

impl Credential {
    fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
        }
    }

    /// The SMBIOS string; the base64 form keeps arbitrary content free of commas.
    pub fn smbios_value(&self) -> String {
        format!(
            "io.systemd.credential.binary:{}={}",
            self.name,
            BASE64.encode(&self.value)
        )
    }
}

/// The service that turns `udev.rules.*` credentials into rules, before udev starts.
const UDEV_CREDENTIALS_SERVICE: &str = "systemd-udev-load-credentials.service";

/// The rules that mark the built-in panels of the machine, as a profile of a real one would
/// where its connector does not tell; none when no output is built in.
fn panel_rules(outputs: &[Output]) -> Option<Credential> {
    let rules: String = outputs
        .iter()
        .filter(|output| output.built_in)
        .map(|output| {
            format!(
                "SUBSYSTEM==\"drm\", KERNEL==\"card*-{}\", ENV{{HEARTH_BUILT_IN}}=\"1\"\n",
                output.connector
            )
        })
        .collect();
    (!rules.is_empty()).then(|| Credential::new("udev.rules.90-hearth-vm-panels", rules))
}

/// The programs that systemd restarts when they are slow to start or to answer.
const WATCHED_UNITS: [&str; 3] = [COMPOSITOR_UNIT, SHELL_UNIT, RECOVERY_UNIT];

/// Ten times the limits of the image's units, for a processor that QEMU emulates: it is many
/// times slower than that of any machine the limits are meant for.
const EMULATED_LIMITS: &str =
    "[Unit]\nStartLimitIntervalSec=1500\n[Service]\nWatchdogSec=50\nTimeoutStartSec=300\n";

/// The same for the graphics card, which the session waits for.
const EMULATED_GPU_LIMIT: &str = "[Unit]\nJobRunningTimeoutSec=200\n";

/// The same for the first screen of a version on trial.
const EMULATED_CONFIRMATION_LIMIT: &str = "[Unit]\nJobTimeoutSec=1200\n";

/// The same for the shell, which shows the boot scene before logind powers off.
const EMULATED_INHIBITOR_LIMIT: &str = "[Login]\nInhibitDelayMaxSec=50\n";

/// Where logind reads what comes over the image's settings.
const LOGIND_DROP_INS: &str = "/run/systemd/logind.conf.d";

/// tmpfiles.d lines that give the watched units [`EMULATED_LIMITS`], and logind
/// [`EMULATED_INHIBITOR_LIMIT`].
fn emulated_limits_tmpfiles() -> String {
    let drop_ins = WATCHED_UNITS.map(|unit| {
        let drop_ins = format!("{RUNTIME_USER_UNITS}/{unit}.d");
        directory(&drop_ins) + &file(&format!("{drop_ins}/50-vm-emulated.conf"), EMULATED_LIMITS)
    });
    [
        directory(RUNTIME_USER_UNITS),
        drop_ins.concat(),
        directory(LOGIND_DROP_INS),
        file(
            &format!("{LOGIND_DROP_INS}/60-vm-emulated.conf"),
            EMULATED_INHIBITOR_LIMIT,
        ),
    ]
    .concat()
}

/// All credentials needed to run `scenario` on `outputs`, with the journal forwarded to the host
/// on vsock port `journal_port`.
pub fn credentials(scenario: Scenario, machine: Machine<'_>, journal_port: u32) -> Vec<Credential> {
    let mut credentials = vec![
        Credential::new(
            "journal.forward_to_socket",
            format!("vsock:{VMADDR_CID_HOST}:{journal_port}"),
        ),
        Credential::new("systemd.extra-unit.run-hearthvm.mount", RESULTS_MOUNT_UNIT),
        Credential::new(
            format!("systemd.extra-unit.{RESULTS_SERVICE}"),
            RESULTS_SERVICE_UNIT,
        ),
        Credential::new(
            format!("systemd.extra-unit.{LATE_FRAMES_SERVICE}"),
            LATE_FRAMES_SERVICE_UNIT,
        ),
    ];
    credentials.extend(panel_rules(machine.outputs));
    match scenario {
        Scenario::Boot
        | Scenario::Rescue
        | Scenario::DamagedSystem
        | Scenario::AlteredKernel
        | Scenario::SelfTest => {}
        Scenario::Services => credentials.extend([
            Credential::new(
                format!("systemd.extra-unit.{SOUND_CARD_SERVICE}"),
                sound_card_unit(),
            ),
            Credential::new(
                "tmpfiles.extra",
                file(SOUND_CARD_CONTROLS_PATH, SOUND_CARD_CONTROLS)
                    + &session_unit_tmpfiles(SERVICES_UNIT, &services_unit()),
            ),
        ]),
        Scenario::Update | Scenario::Rollback => {
            credentials.extend([
                Credential::new("systemd.extra-unit.run-payload.mount", PAYLOAD_MOUNT_UNIT),
                Credential::new(
                    format!("systemd.extra-unit.{GAMEPAD_UNIT}"),
                    gamepad_unit(scenario, machine),
                ),
                Credential::new(format!("systemd.extra-unit.{VERSION_UNIT}"), version_unit()),
            ]);
            credentials.push(if scenario == Scenario::Rollback {
                Credential::new(
                    format!("systemd.extra-unit.{BREAK_SHELL_SERVICE}"),
                    break_shell_unit(scenario),
                )
            } else {
                Credential::new(
                    format!("systemd.extra-unit.{LOSE_UPDATE_SERVICE}"),
                    lose_update_unit(),
                )
            });
        }
        Scenario::OnlineUpdate => credentials.extend([
            Credential::new("systemd.extra-unit.run-payload.mount", PAYLOAD_MOUNT_UNIT),
            Credential::new(
                format!("systemd.extra-unit.{GAMEPAD_UNIT}"),
                gamepad_unit(scenario, machine),
            ),
            Credential::new(format!("systemd.extra-unit.{VERSION_UNIT}"), version_unit()),
        ]),
        Scenario::PowerCuts => credentials.extend([
            Credential::new("systemd.extra-unit.run-payload.mount", PAYLOAD_MOUNT_UNIT),
            Credential::new(
                format!("systemd.extra-unit.{GAMEPAD_UNIT}"),
                gamepad_unit(scenario, machine),
            ),
            Credential::new(format!("systemd.extra-unit.{VERSION_UNIT}"), version_unit()),
            Credential::new(
                "tmpfiles.extra",
                session_unit_tmpfiles(DATA_UNIT, &data_unit()),
            ),
        ]),
        Scenario::FactoryReset => credentials.extend([
            Credential::new("systemd.extra-unit.run-payload.mount", PAYLOAD_MOUNT_UNIT),
            Credential::new(
                format!("systemd.extra-unit.{GAMEPAD_UNIT}"),
                gamepad_unit(scenario, machine),
            ),
            Credential::new(format!("systemd.extra-unit.{VERSION_UNIT}"), version_unit()),
            Credential::new(
                "tmpfiles.extra",
                [
                    session_unit_tmpfiles(DATA_UNIT, &data_unit()),
                    user_unit_tmpfiles(WRITE_UPDATE_UNIT, &write_update_unit()),
                ]
                .concat(),
            ),
        ]),
        Scenario::Recovery => credentials.extend([
            Credential::new("systemd.extra-unit.run-payload.mount", PAYLOAD_MOUNT_UNIT),
            Credential::new(
                format!("systemd.extra-unit.{GAMEPAD_UNIT}"),
                gamepad_unit(scenario, machine),
            ),
            Credential::new(format!("systemd.extra-unit.{VERSION_UNIT}"), version_unit()),
            Credential::new(
                format!("systemd.extra-unit.{BREAK_SHELL_SERVICE}"),
                break_shell_unit(scenario),
            ),
            Credential::new(
                "tmpfiles.extra",
                session_unit_tmpfiles(DATA_UNIT, &data_unit()),
            ),
        ]),
        Scenario::NoSession => {
            let drop_ins: String = [SHELL_UNIT, RECOVERY_UNIT]
                .map(|unit| {
                    let drop_ins = format!("{RUNTIME_USER_UNITS}/{unit}.d");
                    let drop_in = file(&format!("{drop_ins}/50-vm.conf"), NO_GRAPHICS);
                    [directory(&drop_ins), drop_in].concat()
                })
                .concat();
            let user_units = directory(RUNTIME_USER_UNITS);
            credentials.push(Credential::new(
                "tmpfiles.extra",
                [user_units, drop_ins].concat(),
            ));
        }
        Scenario::Install => credentials.extend([
            Credential::new("systemd.extra-unit.run-payload.mount", PAYLOAD_MOUNT_UNIT),
            Credential::new(
                format!("systemd.extra-unit.{GAMEPAD_UNIT}"),
                gamepad_unit(scenario, machine),
            ),
            Credential::new(
                "tmpfiles.extra",
                [
                    session_unit_tmpfiles(MEDIUM_UNIT, &medium_unit()),
                    session_unit_tmpfiles(INSTALLED_UNIT, &installed_unit()),
                ]
                .concat(),
            ),
        ]),
        Scenario::Wireless => credentials.extend([
            Credential::new("systemd.extra-unit.run-payload.mount", PAYLOAD_MOUNT_UNIT),
            Credential::new(
                format!("systemd.extra-unit.{ACCESS_POINT_SERVICE}"),
                ACCESS_POINT_SERVICE_UNIT,
            ),
            Credential::new(
                format!("systemd.extra-unit.{ADAPTER_SERVICE}"),
                ADAPTER_SERVICE_UNIT,
            ),
            Credential::new(
                format!("systemd.extra-unit.{NETWORK_RESTART}.path"),
                NETWORK_RESTART_PATH_UNIT,
            ),
            Credential::new(
                format!("systemd.extra-unit.{NETWORK_RESTART}.service"),
                NETWORK_RESTART_SERVICE_UNIT,
            ),
            Credential::new(
                "systemd.unit-dropin.NetworkManager.service",
                LATE_NETWORK_DROPIN,
            ),
            Credential::new(
                "systemd.unit-dropin.systemd-resolved.service",
                LATE_NETWORK_DROPIN,
            ),
            Credential::new(
                "tmpfiles.extra",
                session_unit_tmpfiles(WIRELESS_UNIT, &wireless_unit()),
            ),
        ]),
        Scenario::Controller
        | Scenario::TwoDiscs
        | Scenario::SeveralConsoles
        | Scenario::MachineFit => credentials.extend([
            Credential::new("systemd.extra-unit.run-payload.mount", PAYLOAD_MOUNT_UNIT),
            Credential::new(
                format!("systemd.extra-unit.{GAMEPAD_UNIT}"),
                gamepad_unit(scenario, machine),
            ),
        ]),
        Scenario::Play
        | Scenario::TwoScreens
        | Scenario::RoundTrips
        | Scenario::ShellKilled
        | Scenario::Profiles
        | Scenario::InputPlumberKilled => credentials.extend([
            Credential::new("systemd.extra-unit.run-payload.mount", PAYLOAD_MOUNT_UNIT),
            Credential::new(
                format!("systemd.extra-unit.{LIBRARY_SERVICE}"),
                library_unit(scenario),
            ),
            Credential::new(
                format!("systemd.extra-unit.{SAVES_SERVICE}"),
                SAVES_SERVICE_UNIT,
            ),
            Credential::new(
                format!("systemd.extra-unit.{GAMEPAD_UNIT}"),
                gamepad_unit(scenario, machine),
            ),
        ]),
        Scenario::Import | Scenario::GamesDrive | Scenario::WindowsGame => {
            credentials.extend([
                Credential::new("systemd.extra-unit.run-payload.mount", PAYLOAD_MOUNT_UNIT),
                Credential::new(
                    format!("systemd.extra-unit.{SAVES_SERVICE}"),
                    SAVES_SERVICE_UNIT,
                ),
                Credential::new(
                    format!("systemd.extra-unit.{GAMEPAD_UNIT}"),
                    gamepad_unit(scenario, machine),
                ),
            ]);
            if scenario == Scenario::WindowsGame {
                credentials.extend([
                    Credential::new(
                        format!("systemd.extra-unit.{VULKAN_SERVICE}"),
                        vulkan_service_unit(),
                    ),
                    Credential::new("tmpfiles.extra", vulkan_manifest_tmpfiles()),
                ]);
            }
        }
        Scenario::InitrdFailure | Scenario::SystemFailure => credentials.push(Credential::new(
            format!("systemd.extra-unit.{FAILURE_UNIT}"),
            failure_unit(scenario),
        )),
        Scenario::Crash | Scenario::EarlyCrash | Scenario::Hang => {
            credentials.push(Credential::new(
                "tmpfiles.extra",
                session_unit_tmpfiles(CRASH_SERVICE, &crash_unit(scenario)),
            ));
        }
        Scenario::Games => {
            credentials.extend([
                Credential::new("systemd.extra-unit.run-payload.mount", PAYLOAD_MOUNT_UNIT),
                Credential::new(
                    format!("systemd.extra-unit.{PAYLOAD_SERVICE}"),
                    payload_service_unit(),
                ),
                Credential::new(
                    format!("systemd.extra-unit.{VULKAN_SERVICE}"),
                    vulkan_service_unit(),
                ),
                // The checks drive game units as the shell does, so the shell, which
                // would take over the units they start, is masked.
                Credential::new(
                    "tmpfiles.extra",
                    [
                        session_unit_tmpfiles(GAMES_CHECK_UNIT, &games_check_unit()),
                        format!("L {RUNTIME_USER_UNITS}/{SHELL_UNIT} - - - - /dev/null\n"),
                        vulkan_manifest_tmpfiles(),
                    ]
                    .concat(),
                ),
            ]);
        }
    }
    if machine.emulated {
        credentials.push(Credential::new(
            "systemd.unit-dropin.dev-hearth-gpu.device~60-vm-emulated",
            EMULATED_GPU_LIMIT,
        ));
        credentials.push(Credential::new(
            format!("systemd.unit-dropin.{CONFIRM_UNIT}~60-vm-emulated"),
            EMULATED_CONFIRMATION_LIMIT,
        ));
        let limits = emulated_limits_tmpfiles();
        match credentials
            .iter_mut()
            .find(|credential| credential.name == "tmpfiles.extra")
        {
            Some(tmpfiles) => tmpfiles.value.push_str(&limits),
            None => credentials.push(Credential::new("tmpfiles.extra", limits)),
        }
    }
    credentials
}

/// What makes the guest take the server with `certificate` for the one of the releases.
pub fn release_credentials(certificate: &str) -> [Credential; 2] {
    [
        Credential::new(
            format!("systemd.extra-unit.{RELEASE_SERVICE}"),
            release_unit(),
        ),
        Credential::new("tmpfiles.extra", file(RELEASE_CERTIFICATE, certificate)),
    ]
}

/// Extra kernel command line arguments, handed to systemd-stub. `serial_port` takes the
/// kernel's messages.
pub fn kernel_cmdline(serial_port: &str, scenario: Scenario, outputs: &[Output]) -> String {
    let mut cmdline = format!(
        "console={serial_port} systemd.wants={RESULTS_SERVICE} systemd.wants={LATE_FRAMES_SERVICE}"
    );
    match scenario {
        // The initrd reads only `rd.` options for its own units.
        Scenario::InitrdFailure => {
            let _ = write!(cmdline, " rd.systemd.wants={FAILURE_UNIT}");
        }
        Scenario::SystemFailure => {
            let _ = write!(cmdline, " systemd.wants={FAILURE_UNIT}");
        }
        Scenario::Update => {
            let _ = write!(
                cmdline,
                " systemd.wants={VERSION_UNIT} systemd.wants={LOSE_UPDATE_SERVICE} \
                 systemd.wants={GAMEPAD_UNIT}"
            );
        }
        Scenario::OnlineUpdate => {
            let _ = write!(
                cmdline,
                " systemd.wants={VERSION_UNIT} systemd.wants={RELEASE_SERVICE} \
                 systemd.wants={GAMEPAD_UNIT}"
            );
        }
        Scenario::PowerCuts | Scenario::FactoryReset => {
            let _ = write!(
                cmdline,
                " systemd.wants={VERSION_UNIT} systemd.wants={GAMEPAD_UNIT}"
            );
        }
        Scenario::Rollback | Scenario::Recovery => {
            let _ = write!(
                cmdline,
                " systemd.wants={VERSION_UNIT} systemd.wants={BREAK_SHELL_SERVICE} \
                 systemd.wants={GAMEPAD_UNIT}"
            );
        }
        Scenario::Rescue => cmdline.push_str(" systemd.unit=rescue.target"),
        Scenario::Games => {
            let _ = write!(
                cmdline,
                " systemd.wants={PAYLOAD_SERVICE} systemd.wants={VULKAN_SERVICE}"
            );
        }
        Scenario::Services => {
            let _ = write!(cmdline, " systemd.wants={SOUND_CARD_SERVICE}");
        }
        Scenario::Controller
        | Scenario::Install
        | Scenario::TwoDiscs
        | Scenario::SeveralConsoles
        | Scenario::MachineFit => {
            let _ = write!(cmdline, " systemd.wants={GAMEPAD_UNIT}");
        }
        Scenario::Wireless => {
            let _ = write!(
                cmdline,
                " systemd.wants={ACCESS_POINT_SERVICE} systemd.wants={ADAPTER_SERVICE} \
                 systemd.wants={NETWORK_RESTART}.path"
            );
        }
        Scenario::Play
        | Scenario::TwoScreens
        | Scenario::RoundTrips
        | Scenario::ShellKilled
        | Scenario::Profiles
        | Scenario::InputPlumberKilled => {
            let _ = write!(
                cmdline,
                " systemd.wants={LIBRARY_SERVICE} systemd.wants={SAVES_SERVICE} \
                 systemd.wants={GAMEPAD_UNIT}"
            );
        }
        Scenario::Import | Scenario::GamesDrive | Scenario::WindowsGame => {
            let _ = write!(
                cmdline,
                " systemd.wants={SAVES_SERVICE} systemd.wants={GAMEPAD_UNIT}"
            );
            if scenario == Scenario::WindowsGame {
                let _ = write!(cmdline, " systemd.wants={VULKAN_SERVICE}");
            }
        }
        Scenario::Boot
        | Scenario::Crash
        | Scenario::EarlyCrash
        | Scenario::Hang
        | Scenario::DamagedSystem
        | Scenario::AlteredKernel
        | Scenario::NoSession
        | Scenario::SelfTest => {}
    }
    if outputs.iter().any(|output| output.built_in) {
        let _ = write!(cmdline, " systemd.wants={UDEV_CREDENTIALS_SERVICE}");
    }
    for output in outputs {
        if let Some(orientation) = output.panel_orientation {
            let _ = write!(
                cmdline,
                " video={}:panel_orientation={}",
                output.connector,
                orientation.as_str()
            );
        }
    }
    cmdline
}

/// tmpfiles.d lines installing the user unit `name`, which the user session starts.
fn session_unit_tmpfiles(name: &str, content: &str) -> String {
    let wants = format!("{RUNTIME_USER_UNITS}/hearth-session.target.wants");
    [
        user_unit_tmpfiles(name, content),
        directory(&wants),
        format!("L {wants}/{name} - - - - {RUNTIME_USER_UNITS}/{name}\n"),
    ]
    .concat()
}

/// tmpfiles.d lines installing the user unit `name`.
fn user_unit_tmpfiles(name: &str, content: &str) -> String {
    [
        directory(RUNTIME_USER_UNITS),
        file(&format!("{RUNTIME_USER_UNITS}/{name}"), content),
    ]
    .concat()
}

fn directory(path: &str) -> String {
    format!("d {path} 0755 root root -\n")
}

fn file(path: &str, content: &str) -> String {
    format!("f~ {path} 0644 root root - {}\n", BASE64.encode(content))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::output::parse;

    fn decode(encoded: &str) -> String {
        let bytes = BASE64.decode(encoded).unwrap_or_default();
        String::from_utf8(bytes).unwrap_or_default()
    }

    fn machine(outputs: &[Output], controllers: u32) -> Machine<'_> {
        Machine {
            outputs,
            controllers,
            emulated: false,
        }
    }

    #[test]
    fn smbios_value_is_base64_encoded() {
        let credential = Credential::new("tmpfiles.extra", "a,b\n");
        assert_eq!(
            credential.smbios_value(),
            "io.systemd.credential.binary:tmpfiles.extra=YSxiCg=="
        );
    }

    #[test]
    fn kernel_cmdline_sets_panel_orientations() {
        let outputs = [
            parse("Virtual-1=800x1280:right_side_up"),
            parse("Virtual-2=1920x1080"),
        ];
        assert_eq!(
            kernel_cmdline("ttyS0", Scenario::Boot, &outputs),
            "console=ttyS0 systemd.wants=hearth-vm-results.service \
             systemd.wants=hearth-vm-late-frames.service \
             video=Virtual-1:panel_orientation=right_side_up"
        );
        assert!(!kernel_cmdline("ttyS0", Scenario::Boot, &outputs[1..]).contains("video="));
        assert!(
            kernel_cmdline("ttyS0", Scenario::Games, &outputs[1..]).ends_with(
                " systemd.wants=hearth-vm-payload.service systemd.wants=hearth-vm-vulkan.service"
            )
        );
        assert!(
            kernel_cmdline("ttyS0", Scenario::Services, &outputs[1..])
                .ends_with(" systemd.wants=hearth-vm-sound-card.service")
        );
    }

    #[test]
    fn built_in_panels_are_marked_through_udev() {
        let mut outputs = [
            parse("Virtual-1=800x1280:right_side_up"),
            parse("Virtual-2=1920x1080"),
        ];
        assert_eq!(panel_rules(&outputs), None);
        assert!(
            !kernel_cmdline("ttyS0", Scenario::Boot, &outputs).contains(UDEV_CREDENTIALS_SERVICE)
        );
        outputs[0].built_in = true;
        let rules = Credential::new(
            "udev.rules.90-hearth-vm-panels",
            "SUBSYSTEM==\"drm\", KERNEL==\"card*-Virtual-1\", ENV{HEARTH_BUILT_IN}=\"1\"\n",
        );
        assert!(credentials(Scenario::Boot, machine(&outputs, 0), 1024).contains(&rules));
        assert!(
            kernel_cmdline("ttyS0", Scenario::Boot, &outputs).contains(UDEV_CREDENTIALS_SERVICE)
        );
    }

    #[test]
    fn kernel_cmdline_makes_boot_fail_only_in_failure_scenarios() {
        let outputs = [parse("Virtual-1=1920x1080")];
        assert!(
            kernel_cmdline("ttyS0", Scenario::InitrdFailure, &outputs)
                .contains(" rd.systemd.wants=hearth-vm-failure.service")
        );
        assert!(
            kernel_cmdline("ttyS0", Scenario::SystemFailure, &outputs)
                .contains(" systemd.wants=hearth-vm-failure.service")
        );
        assert!(
            kernel_cmdline("ttyS0", Scenario::Rescue, &outputs)
                .ends_with(" systemd.unit=rescue.target")
        );
        for scenario in [Scenario::Boot, Scenario::Crash, Scenario::Games] {
            let cmdline = kernel_cmdline("ttyS0", scenario, &outputs);
            assert!(
                !cmdline.contains("failure") && !cmdline.contains("systemd.unit="),
                "{cmdline}"
            );
        }
    }

    #[test]
    fn failure_unit_runs_only_in_its_boot_stage() {
        assert!(
            failure_unit(Scenario::InitrdFailure)
                .contains("\nConditionPathExists=/etc/initrd-release\n")
        );
        assert!(
            failure_unit(Scenario::SystemFailure)
                .contains("\nConditionPathExists=!/etc/initrd-release\n")
        );
    }

    #[test]
    fn crash_tmpfiles_install_and_enable_the_crash_unit() {
        let crash_unit = crash_unit(Scenario::Crash);
        let tmpfiles = session_unit_tmpfiles(CRASH_SERVICE, &crash_unit);
        let lines: Vec<&str> = tmpfiles.lines().collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0], "d /run/systemd/user 0755 root root -");
        let unit = lines[1]
            .strip_prefix("f~ /run/systemd/user/hearth-vm-crash.service 0644 root root - ")
            .unwrap_or_default();
        assert_eq!(decode(unit), crash_unit);
        assert_eq!(
            lines[2],
            "d /run/systemd/user/hearth-session.target.wants 0755 root root -"
        );
        assert_eq!(
            lines[3],
            "L /run/systemd/user/hearth-session.target.wants/hearth-vm-crash.service \
             - - - - /run/systemd/user/hearth-vm-crash.service"
        );
    }

    #[test]
    fn an_emulated_machine_gets_more_time_beside_what_the_scenario_installs() {
        for scenario in [Scenario::Boot, Scenario::Crash] {
            let real = credentials(scenario, machine(&[], 0), 1024);
            let emulated = credentials(
                scenario,
                Machine {
                    emulated: true,
                    ..machine(&[], 0)
                },
                1024,
            );
            let tmpfiles = |credentials: &[Credential]| -> Vec<String> {
                credentials
                    .iter()
                    .filter(|credential| credential.name == "tmpfiles.extra")
                    .map(|credential| credential.value.clone())
                    .collect()
            };
            assert_eq!(
                tmpfiles(&emulated),
                [tmpfiles(&real).concat() + &emulated_limits_tmpfiles()]
            );
        }
        let lines = emulated_limits_tmpfiles();
        let shell =
            "f~ /run/systemd/user/hearth-shell.service.d/50-vm-emulated.conf 0644 root root - ";
        let content = lines.lines().find_map(|line| line.strip_prefix(shell));
        assert_eq!(content.map(decode).as_deref(), Some(EMULATED_LIMITS));
    }

    #[test]
    fn credentials_carry_units_and_crash_tmpfiles() {
        let names = |scenario| -> Vec<String> {
            credentials(scenario, machine(&[], 0), 1024)
                .into_iter()
                .map(|credential| credential.name)
                .collect()
        };
        assert_eq!(
            names(Scenario::Boot),
            [
                "journal.forward_to_socket",
                "systemd.extra-unit.run-hearthvm.mount",
                "systemd.extra-unit.hearth-vm-results.service",
                "systemd.extra-unit.hearth-vm-late-frames.service",
            ]
        );
        assert_eq!(
            names(Scenario::Crash).last().map(String::as_str),
            Some("tmpfiles.extra")
        );
        assert_eq!(
            names(Scenario::Games)[4..],
            [
                "systemd.extra-unit.run-payload.mount",
                "systemd.extra-unit.hearth-vm-payload.service",
                "systemd.extra-unit.hearth-vm-vulkan.service",
                "tmpfiles.extra",
            ]
        );
        assert!(PAYLOAD_MOUNT_UNIT.contains(&format!("What={PAYLOAD_MOUNT_TAG}\n")));
        assert!(services_unit().contains("\nWants=dev-disk-by\\x2dlabel-HEARTHUSB.device\n"));
        assert!(
            gamepad_unit(Scenario::Controller, machine(&[], 0)).contains(&format!(
                "ExecStart=/run/payload/{GAMEPAD_BINARY} replay /run/payload/{GAMEPAD_RECORDING}\n"
            ))
        );
        assert!(gamepad_unit(Scenario::RoundTrips, machine(&[], 1)).contains(&format!(
            "ExecStart=/run/payload/{GAMEPAD_BINARY} --handheld round-trips /run/payload/{PLAY_RECORDING} \
             --count {ROUND_TRIPS}\n"
        )));
        assert!(
            !names(Scenario::Import)
                .iter()
                .any(|name| name.contains(LIBRARY_SERVICE)),
            "the games come from the USB drive alone"
        );
        for (scenario, game) in [
            (Scenario::Play, TEST_ROM),
            (Scenario::Import, IMPORTED_ROM),
            (Scenario::Import, IMPORTED_COVER),
            (Scenario::Import, IMPORTED_PACKAGE),
            (Scenario::Import, DAMAGED_PACKAGE),
            (Scenario::GamesDrive, TEST_ROM),
            (Scenario::TwoScreens, TWO_SCREEN_TEST_ROM),
            (Scenario::TwoDiscs, FIRST_TEST_DISC),
            (Scenario::TwoDiscs, SECOND_TEST_DISC),
            (Scenario::SeveralConsoles, GAME_GEAR_ROM),
            (Scenario::SeveralConsoles, MASTER_SYSTEM_ROM),
            (Scenario::MachineFit, HEAVY_GAME),
            (Scenario::MachineFit, REFUSED_GAME),
            (Scenario::WindowsGame, WINDOWS_INSTALLER),
        ] {
            assert!(payload_files(scenario).contains(&game));
            assert!(game.starts_with(&format!("{}/", games_folder(scenario))));
        }
        for scenario in [Scenario::Play, Scenario::TwoScreens] {
            assert!(library_unit(scenario).contains(&format!(
                "ExecStart=/run/payload/{LIBRARY_BINARY} /run/payload/{}\n",
                games_folder(scenario)
            )));
        }
        assert!(RESULTS_MOUNT_UNIT.contains(&format!("What={RESULTS_MOUNT_TAG}\n")));
    }

    #[test]
    fn the_games_check_runs_from_where_game_units_can_start_it() {
        assert!(payload_service_unit().contains(&format!(" {GAMES_CHECK_PATH}\n")));
        assert!(games_check_unit().contains(&format!("\nExecStart={GAMES_CHECK_PATH} run ")));
        for replaced in ["/home/", "/tmp/", "/var/", "/run/"] {
            assert!(!GAMES_CHECK_PATH.starts_with(replaced), "{replaced}");
        }
    }

    #[test]
    fn journal_is_forwarded_to_the_host_over_vsock() {
        let credentials = credentials(Scenario::Boot, machine(&[], 0), 1024);
        assert_eq!(
            credentials.first(),
            Some(&Credential::new(
                "journal.forward_to_socket",
                "vsock:2:1024"
            ))
        );
    }
}
