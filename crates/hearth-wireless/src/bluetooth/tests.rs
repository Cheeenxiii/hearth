//! The client against a fake BlueZ on a private bus.

use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::Sender;
use async_io::block_on;
use hearth_test_bluez::{ADAPTER, FakeBluez, OTHER_ADAPTER, Script, path};
use hearth_test_inputplumber::SystemBus;
use tempfile::TempDir;
use zbus::connection::Builder;

use super::*;
use crate::test_log::Log;

const TIMEOUT: Duration = Duration::from_secs(10);
/// Long enough for what must not happen to happen.
const QUIET: Duration = Duration::from_millis(100);

const PAD: &str = "dev_AA_00_00_00_00_01";
const OTHER_PAD: &str = "dev_AA_00_00_00_00_02";
const KEYBOARD: &str = "dev_AA_00_00_00_00_03";
const HEADPHONES: &str = "dev_AA_00_00_00_00_04";
const NAMELESS: &str = "dev_AA_00_00_00_00_05";
const MOUSE: &str = "dev_AA_00_00_00_00_06";

const SHORT: Delays = Delays {
    search: Duration::from_millis(30),
    rediscovery: Duration::from_secs(5),
    repair: Duration::from_millis(30),
    gather: Duration::from_millis(30),
    attempt: Duration::from_millis(30),
    release: Duration::from_millis(30),
    pairing: TIMEOUT,
    code: TIMEOUT,
    adapter: Duration::from_millis(30),
    connect: Duration::from_millis(10),
    settlement: Duration::from_millis(30),
};

/// For the pairings that fail when their time is up.
const HASTY: Delays = Delays {
    pairing: Duration::from_secs(1),
    ..SHORT
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The client, on a thread of its own, and the bus it is on.
struct Console {
    commands: Sender<Command>,
    events: Receiver<Event>,
    bus: SystemBus,
    log: Log,
    _dir: TempDir,
}

impl Console {
    fn start() -> TestResult<Console> {
        Console::start_with(SHORT)
    }

    fn start_with(delays: Delays) -> TestResult<Console> {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let (commands, receiver) = async_channel::unbounded();
        let (sender, events) = mpsc::channel();
        let address = bus.address().to_owned();
        let log = Log::default();
        let recorded = log.clone();
        thread::spawn(move || {
            let _guard = recorded.record();
            block_on(serve_through(
                async || Builder::address(address.as_str()).build().await,
                delays,
                receiver,
                |event| {
                    // The test may have ended.
                    let _ = sender.send(event);
                },
            ));
        });
        Ok(Console {
            commands,
            events,
            bus,
            log,
            _dir: dir,
        })
    }

    fn with_bluez() -> TestResult<(Console, FakeBluez)> {
        Console::with_bluez_and(SHORT)
    }

    fn with_bluez_and(delays: Delays) -> TestResult<(Console, FakeBluez)> {
        let console = Console::start_with(delays)?;
        let bluez = FakeBluez::start(console.bus.address())?;
        bluez.wait_for_agent()?;
        Ok((console, bluez))
    }

    fn send(&self, command: Command) -> TestResult {
        Ok(self.commands.try_send(command)?)
    }

    /// The first event that `wanted` takes; the others before it are dropped.
    fn wait<T>(&self, wanted: impl Fn(Event) -> Option<T>) -> TestResult<T> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if let Some(found) = wanted(self.events.recv_timeout(left)?) {
                return Ok(found);
            }
        }
    }

    fn wait_for(&self, event: &Event) -> TestResult {
        self.wait(|got| (got == *event).then_some(()))
    }

    /// Waits until exactly the devices named are found, in this order.
    fn wait_found(&self, names: &[&str]) -> TestResult<Vec<Device>> {
        self.wait(|event| match event {
            Event::Found(devices) if self::names(&devices) == names => Some(devices),
            _ => None,
        })
    }

    fn wait_paired(&self, names: &[&str]) -> TestResult<Vec<Device>> {
        self.wait(|event| match event {
            Event::Paired(devices) if self::names(&devices) == names => Some(devices),
            _ => None,
        })
    }

    fn wait_end(&self) -> TestResult<(DeviceId, Result<(), Failure>)> {
        self.wait(|event| match event {
            Event::PairingEnded { device, result } => Some((device, result)),
            _ => None,
        })
    }

    /// Searches, and pairs `device` once it is found under `name`.
    fn pair(&self, device: &str, name: &str) -> TestResult {
        self.send(Command::StartSearch)?;
        self.wait_found(&[name])?;
        self.send(Command::Pair(id(device)))
    }
}

fn id(device: &str) -> DeviceId {
    DeviceId(device.to_owned())
}

fn names(devices: &[Device]) -> Vec<&str> {
    devices.iter().map(|device| device.name.as_str()).collect()
}

#[test]
fn bluez_may_start_late_and_restart() -> TestResult {
    let console = Console::start()?;
    console.wait_for(&Event::Adapter(Adapter::Absent))?;
    console.send(Command::StartSearch)?;
    for _ in 0..2 {
        let bluez = FakeBluez::start(console.bus.address())?;
        bluez.bring(PAD, "Pad", "input-gaming", &[Script::JustWorks])?;
        assert_eq!(bluez.wait_for_agent()?, "DisplayYesNo");
        console.wait_found(&["Pad"])?;
        bluez.stop()?;
        console.wait_for(&Event::Adapter(Adapter::Absent))?;
        console.wait_found(&[])?;
    }
    Ok(())
}

#[test]
fn a_search_reports_the_devices_of_use_in_order_until_it_stops() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    console.wait_for(&Event::Adapter(Adapter::Off))?;
    bluez.bring(PAD, "Pad\n", "input-gaming", &[])?;
    bluez.bring(NAMELESS, "AA-00-00-00-00-05", "input-gaming", &[])?;
    bluez.bring(MOUSE, "Mouse", "input-mouse", &[])?;
    console.send(Command::StartSearch)?;
    console.wait_found(&["Pad"])?;
    bluez.bring(HEADPHONES, "Headphones", "audio-headphones", &[])?;
    bluez.bring(KEYBOARD, "A keyboard", "input-keyboard", &[])?;
    let found = console.wait_found(&["Pad", "Headphones", "A keyboard"])?;
    let kinds: Vec<Kind> = found.iter().map(|device| device.kind).collect();
    assert_eq!(kinds, [Kind::Gamepad, Kind::Audio, Kind::Keyboard]);
    console.send(Command::StopSearch)?;
    console.wait_found(&[])?;
    Ok(bluez.wait_for_call("StopDiscovery", "")?)
}

#[test]
fn a_search_that_fails_is_reported_once_and_tried_again() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    bluez.refuse_searches(3);
    bluez.bring(PAD, "Pad", "input-gaming", &[])?;
    console.send(Command::StartSearch)?;
    let mut failures = 0;
    loop {
        match console.events.recv_timeout(TIMEOUT)? {
            Event::SearchFailed(failure) => {
                assert_eq!(failure, Failure::Other);
                failures += 1;
            }
            Event::Found(found) if names(&found) == ["Pad"] => break,
            _ => {}
        }
    }
    assert_eq!(failures, 1);
    Ok(())
}

#[test]
fn a_gamepad_is_paired_trusted_and_connected_without_a_question() -> TestResult {
    for script in [Script::JustWorks, Script::Confirm(1), Script::PinCode] {
        let (console, bluez) = Console::with_bluez()?;
        bluez.bring(PAD, "Pad", "input-gaming", &[script])?;
        console.pair(PAD, "Pad")?;
        let mut events = Vec::new();
        loop {
            let event = console.events.recv_timeout(TIMEOUT)?;
            let ended = matches!(event, Event::PairingEnded { .. });
            events.push(event);
            if ended {
                break;
            }
        }
        let pad = Device {
            id: id(PAD),
            name: "Pad".to_owned(),
            address: "aa:00:00:00:00:01".to_owned(),
            kind: Kind::Gamepad,
            connected: true,
            trusted: true,
        };
        // The device being paired stays among those found until it is of use.
        let expected = [
            Event::PairingStarted(id(PAD)),
            Event::Paired(vec![pad]),
            Event::Found(Vec::new()),
            Event::PairingEnded {
                device: id(PAD),
                result: Ok(()),
            },
        ];
        events.retain(|event| !matches!(event, Event::Found(found) if !found.is_empty()));
        assert_eq!(events, expected, "{script:?}");
        assert_eq!(bluez.count("Trusted", PAD), 1);
    }
    Ok(())
}

#[test]
fn the_player_compares_a_code() -> TestResult {
    for (accept, expected) in [(true, Ok(())), (false, Err(Failure::Cancelled))] {
        let (console, bluez) = Console::with_bluez()?;
        bluez.bring(
            KEYBOARD,
            "Keyboard",
            "input-keyboard",
            &[Script::Confirm(42)],
        )?;
        console.pair(KEYBOARD, "Keyboard")?;
        let (device, code) = console.wait(|event| match event {
            Event::Confirm { device, code } => Some((device, code)),
            _ => None,
        })?;
        assert_eq!((device.id, code.as_str()), (id(KEYBOARD), "000042"));
        console.send(if accept {
            Command::Confirm(id(KEYBOARD))
        } else {
            Command::CancelPairing(id(KEYBOARD))
        })?;
        assert_eq!(console.wait_end()?, (id(KEYBOARD), expected));
    }
    Ok(())
}

#[test]
fn a_code_to_type_shows_once_and_goes_with_the_pairing() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    bluez.bring(KEYBOARD, "Keyboard", "input-keyboard", &[Script::Type(7)])?;
    console.pair(KEYBOARD, "Keyboard")?;
    let code = console.wait(|event| match event {
        Event::ShowCode { code, .. } => Some(code),
        _ => None,
    })?;
    assert_eq!(code.as_str(), "000007");
    assert_eq!(format!("{code:?}"), "Code(..)");
    // The second announcement of the code is no news.
    assert!(console.events.recv_timeout(QUIET).is_err());
    bluez.type_code(KEYBOARD);
    console.wait_for(&Event::CodeWithdrawn)?;
    assert_eq!(console.wait_end()?, (id(KEYBOARD), Ok(())));
    Ok(())
}

#[test]
fn bluez_withdraws_a_question() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    bluez.bring(
        KEYBOARD,
        "Keyboard",
        "input-keyboard",
        &[Script::Confirm(1)],
    )?;
    console.pair(KEYBOARD, "Keyboard")?;
    console.wait(|event| matches!(event, Event::Confirm { .. }).then_some(()))?;
    assert!(bluez.asks("Cancel", &()));
    console.wait_for(&Event::CodeWithdrawn)?;
    assert_eq!(console.wait_end()?, (id(KEYBOARD), Err(Failure::Refused)));
    Ok(())
}

#[test]
fn a_failed_pairing_has_a_reason_and_can_be_tried_again() -> TestResult {
    let cases = [
        (Script::Refuses, Failure::Refused),
        (Script::DoesNotAnswer, Failure::NoAnswer),
        (Script::DoesNotConnect, Failure::NotConnected),
    ];
    for (script, failure) in cases {
        let (console, bluez) = Console::with_bluez_and(HASTY)?;
        bluez.bring(PAD, "Pad", "input-gaming", &[script, Script::JustWorks])?;
        console.pair(PAD, "Pad")?;
        assert_eq!(console.wait_end()?, (id(PAD), Err(failure)));
        // Nothing of the failed attempt remains, and its row is still there.
        assert_eq!(
            bluez.count("RemoveDevice", PAD),
            usize::from(script == Script::DoesNotConnect)
        );
        console.send(Command::Pair(id(PAD)))?;
        assert_eq!(console.wait_end()?, (id(PAD), Ok(())));
        assert_eq!(bluez.count("Pair", PAD), 2);
    }
    Ok(())
}

#[test]
fn a_pairing_is_cancelled_and_another_waits_its_turn() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    bluez.bring(PAD, "Pad", "input-gaming", &[Script::Hangs])?;
    console.pair(PAD, "Pad")?;
    bluez.wait_for_call("Pair", PAD)?;
    bluez.bring(OTHER_PAD, "Other", "input-gaming", &[])?;
    console.wait_found(&["Pad", "Other"])?;
    console.send(Command::Pair(id(OTHER_PAD)))?;
    assert_eq!(console.wait_end()?, (id(OTHER_PAD), Err(Failure::Busy)));
    console.send(Command::CancelPairing(id(PAD)))?;
    assert_eq!(console.wait_end()?, (id(PAD), Err(Failure::Cancelled)));
    assert_eq!(bluez.count("CancelPairing", PAD), 1);
    Ok(())
}

#[test]
fn a_device_that_is_not_being_paired_gets_nothing() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    bluez.bring(PAD, "Pad", "input-gaming", &[])?;
    console.pair(PAD, "Pad")?;
    assert_eq!(console.wait_end()?, (id(PAD), Ok(())));
    bluez.bring(OTHER_PAD, "Other", "input-gaming", &[])?;
    console.wait_found(&["Other"])?;

    let (paired, stranger) = (path(PAD)?, path(OTHER_PAD)?);
    let service = "00001124-0000-1000-8000-00805f9b34fb";
    assert!(bluez.asks("AuthorizeService", &(&paired, service)));
    assert!(!bluez.asks("AuthorizeService", &(&stranger, service)));
    for device in [&paired, &stranger] {
        assert!(!bluez.asks("RequestAuthorization", &(device,)));
        assert!(!bluez.asks("RequestPinCode", &(device,)));
        assert!(!bluez.asks("RequestPasskey", &(device,)));
        assert!(!bluez.asks("RequestConfirmation", &(device, 1_u32)));
        assert!(!bluez.asks("DisplayPasskey", &(device, 1_u32, 0_u16)));
        assert!(!bluez.asks("DisplayPinCode", &(device, "123456")));
    }
    assert!(bluez.asks("Cancel", &()));
    assert!(bluez.asks("Release", &()));
    Ok(())
}

#[test]
fn a_device_is_forgotten() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    bluez.bring(HEADPHONES, "Headphones", "audio-headset", &[])?;
    console.pair(HEADPHONES, "Headphones")?;
    console.wait_paired(&["Headphones"])?;
    console.send(Command::StopSearch)?;
    console.send(Command::Forget(id(HEADPHONES)))?;
    console.wait_paired(&[])?;
    assert_eq!(bluez.count("RemoveDevice", HEADPHONES), 1);
    Ok(())
}

#[test]
fn automatic_pairing_takes_gamepads_only_and_goes_on_after_a_failure() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    bluez.bring(KEYBOARD, "Keyboard", "input-keyboard", &[])?;
    bluez.bring(PAD, "Pad", "input-gaming", &[Script::Refuses])?;
    bluez.bring(NAMELESS, "AA-00-00-00-00-05", "input-gaming", &[])?;
    bluez.bring(OTHER_PAD, "Other", "input-gaming", &[Script::Confirm(9)])?;
    console.send(Command::StartAutomaticPairing)?;
    assert_eq!(console.wait_end()?, (id(PAD), Err(Failure::Refused)));
    assert_eq!(console.wait_end()?, (id(OTHER_PAD), Ok(())));
    thread::sleep(QUIET);
    assert_eq!(bluez.count("Pair", KEYBOARD), 0);
    assert_eq!(bluez.count("Pair", NAMELESS), 0);
    Ok(())
}

#[test]
fn a_gamepad_that_nobody_presses_is_forgotten_and_paired_again() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    bluez.bring(PAD, "Pad", "input-gaming", &[])?;
    console.send(Command::StartAutomaticPairing)?;
    assert_eq!(console.wait_end()?, (id(PAD), Ok(())));
    console.send(Command::Release(id(PAD)))?;
    console.wait_paired(&[])?;
    assert_eq!(console.wait_end()?, (id(PAD), Ok(())));
    Ok(())
}

#[test]
fn a_gamepad_paired_automatically_lasts_only_once_it_is_kept() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    bluez.bring(PAD, "Pad", "input-gaming", &[])?;
    console.send(Command::StartAutomaticPairing)?;
    let paired = console.wait_paired(&["Pad"])?;
    assert!(!paired[0].trusted);
    assert_eq!(console.wait_end()?, (id(PAD), Ok(())));
    assert_eq!(bluez.count("Trusted", PAD), 0);
    console.send(Command::StopAutomaticPairing)?;
    console.send(Command::Keep(id(PAD)))?;
    let paired = console.wait_paired(&["Pad"])?;
    assert!(paired[0].trusted);
    thread::sleep(QUIET);
    assert_eq!(bluez.count("Trusted", PAD), 1);
    assert_eq!(bluez.count("RemoveDevice", PAD), 0);
    Ok(())
}

#[test]
fn the_adapter_is_pairable_only_for_a_search_or_a_pairing() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    bluez.wait_pairable(None)?;
    bluez.bring(PAD, "Pad", "input-gaming", &[Script::Hangs])?;
    console.pair(PAD, "Pad")?;
    bluez.wait_for_call("Pair", PAD)?;
    bluez.wait_pairable(Some(ADAPTER))?;
    console.send(Command::StopSearch)?;
    bluez.wait_for_call("StopDiscovery", "")?;
    thread::sleep(QUIET);
    assert_eq!(bluez.count("Pairable", "false"), 1);
    bluez.type_code(PAD);
    assert_eq!(console.wait_end()?, (id(PAD), Ok(())));
    Ok(bluez.wait_pairable(None)?)
}

#[test]
fn bluetooth_stays_off_until_it_is_wanted_again() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    console.send(Command::SetPower(true))?;
    console.wait_for(&Event::Adapter(Adapter::On))?;
    bluez.bring(PAD, "Pad", "input-gaming", &[Script::Hangs])?;
    console.pair(PAD, "Pad")?;
    bluez.wait_for_call("Pair", PAD)?;

    console.send(Command::SetPower(false))?;
    // The end of the pairing and that of the adapter come in either order.
    let (mut ended, mut off) = (false, false);
    while !(ended && off) {
        match console.events.recv_timeout(TIMEOUT)? {
            Event::PairingEnded { device, result } => {
                assert_eq!((device, result), (id(PAD), Err(Failure::Unavailable)));
                ended = true;
            }
            Event::Adapter(Adapter::Off) => off = true,
            _ => {}
        }
    }
    let searches = bluez.count("StartDiscovery", "");
    bluez.add_adapter(OTHER_ADAPTER, true)?;
    console.send(Command::StartAutomaticPairing)?;
    thread::sleep(QUIET);
    assert_eq!(bluez.count("StartDiscovery", ""), searches);
    assert_eq!(bluez.count("Powered", OTHER_ADAPTER), 0);

    console.send(Command::SetPower(true))?;
    console.wait_found(&["Pad"])?;
    Ok(())
}

#[test]
fn automatic_pairing_tries_the_only_gamepad_again() -> TestResult {
    let (console, bluez) = Console::with_bluez_and(HASTY)?;
    let scripts = [
        Script::DoesNotAnswer,
        Script::DoesNotConnect,
        Script::Refuses,
        Script::JustWorks,
    ];
    console.send(Command::StartAutomaticPairing)?;
    bluez.bring(PAD, "Pad", "input-gaming", &scripts)?;
    for expected in [
        Err(Failure::NoAnswer),
        Err(Failure::NotConnected),
        Err(Failure::Refused),
        Ok(()),
    ] {
        assert_eq!(console.wait_end()?, (id(PAD), expected));
    }
    Ok(())
}

#[test]
fn a_gamepad_that_lost_its_pairing_is_paired_anew() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    bluez.bring_paired(PAD, "Pad")?;
    console.wait_paired(&["Pad"])?;
    console.send(Command::StartAutomaticPairing)?;
    bluez.wait_for_call("StartDiscovery", "")?;
    let deadline = Instant::now() + TIMEOUT;
    while bluez.count("RemoveDevice", PAD) == 0 && Instant::now() < deadline {
        bluez.sight(PAD)?;
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(console.wait_end()?, (id(PAD), Ok(())));
    assert_eq!(bluez.count("RemoveDevice", PAD), 1);
    assert_eq!(bluez.count("Pair", PAD), 1);
    Ok(())
}

#[test]
fn an_automatic_pairing_under_way_survives_the_end_of_the_wish() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    bluez.bring(PAD, "Pad", "input-gaming", &[Script::Hangs])?;
    console.send(Command::StartAutomaticPairing)?;
    bluez.wait_for_call("Pair", PAD)?;
    console.send(Command::StopAutomaticPairing)?;
    bluez.wait_for_call("StopDiscovery", "")?;
    bluez.type_code(PAD);
    assert_eq!(console.wait_end()?, (id(PAD), Ok(())));
    Ok(())
}

#[test]
fn an_adapter_removed_ends_the_pairing_and_a_new_one_is_searched() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    bluez.bring(
        PAD,
        "Pad",
        "input-gaming",
        &[Script::Hangs, Script::JustWorks],
    )?;
    console.send(Command::StartAutomaticPairing)?;
    bluez.wait_for_call("Pair", PAD)?;
    bluez.remove_adapter()?;
    assert_eq!(console.wait_end()?, (id(PAD), Err(Failure::Unavailable)));
    console.wait_for(&Event::Adapter(Adapter::Absent))?;
    console.wait_found(&[])?;
    bluez.add_adapter(ADAPTER, true)?;
    console.wait_for(&Event::Adapter(Adapter::On))?;
    assert_eq!(console.wait_end()?, (id(PAD), Ok(())));
    Ok(())
}

#[test]
fn a_restart_of_bluez_ends_the_pairing_and_automatic_pairing_goes_on() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    bluez.bring(PAD, "Pad", "input-gaming", &[Script::Hangs])?;
    console.send(Command::StartAutomaticPairing)?;
    bluez.wait_for_call("Pair", PAD)?;
    bluez.stop()?;
    assert_eq!(console.wait_end()?, (id(PAD), Err(Failure::Unavailable)));
    let bluez = FakeBluez::start(console.bus.address())?;
    bluez.bring(PAD, "Pad", "input-gaming", &[])?;
    assert_eq!(console.wait_end()?, (id(PAD), Ok(())));
    Ok(())
}

#[test]
fn a_pairing_waits_for_bluez_to_connect_the_device() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    let late = Script::ConnectsLate(8);
    bluez.bring(PAD, "Pad", "input-gaming", &[late])?;
    console.pair(PAD, "Pad")?;
    let paired = console.wait_paired(&["Pad"])?;
    assert!(paired[0].connected);
    assert_eq!(console.wait_end()?, (id(PAD), Ok(())));
    assert_eq!(bluez.count("Connect", PAD), 8);
    assert_eq!(bluez.count("RemoveDevice", PAD), 0);
    Ok(())
}

#[test]
fn an_adapter_that_does_not_work_makes_way_for_another() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    bluez.set_works(ADAPTER, false);
    bluez.bring(PAD, "Pad", "input-gaming", &[])?;
    console.send(Command::StartAutomaticPairing)?;
    console.wait_for(&Event::SearchFailed(Failure::Unavailable))?;
    bluez.add_adapter(OTHER_ADAPTER, true)?;
    assert_eq!(console.wait_end()?, (id(PAD), Ok(())));
    Ok(bluez.wait_pairable(Some(OTHER_ADAPTER))?)
}

#[test]
fn adapters_that_do_not_work_take_turns_and_say_so_once() -> TestResult {
    let (console, bluez) = Console::with_bluez()?;
    bluez.set_works(ADAPTER, false);
    bluez.add_adapter(OTHER_ADAPTER, false)?;
    bluez.bring(PAD, "Pad", "input-gaming", &[])?;
    console.send(Command::StartSearch)?;
    console.wait_for(&Event::SearchFailed(Failure::Unavailable))?;
    let deadline = Instant::now() + TIMEOUT;
    while bluez.count("Powered", ADAPTER) < 4 || bluez.count("Powered", OTHER_ADAPTER) < 4 {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
    // The first one works at last, and its turn comes.
    bluez.set_works(ADAPTER, true);
    loop {
        match console.events.recv_timeout(TIMEOUT)? {
            Event::Found(found) if names(&found) == ["Pad"] => break,
            Event::Adapter(Adapter::On) => {}
            event => return Err(format!("{event:?}").into()),
        }
    }
    console.wait_for(&Event::SearchRecovered)
}

#[test]
fn the_log_tells_devices_apart_without_their_address_or_name() -> TestResult {
    let (console, bluez) = Console::with_bluez_and(HASTY)?;
    let scripts = [Script::Refuses, Script::DoesNotConnect, Script::JustWorks];
    bluez.bring(PAD, "Secret name", "input-gaming", &scripts)?;
    console.pair(PAD, "Secret name")?;
    for expected in [Err(Failure::Refused), Err(Failure::NotConnected), Ok(())] {
        assert_eq!(console.wait_end()?, (id(PAD), expected));
        console.send(Command::Pair(id(PAD)))?;
    }
    assert!(!bluez.asks("RequestAuthorization", &(path(OTHER_PAD)?,)));
    let log = console.log.text();
    assert!(log.contains("00_01") && log.contains("00_02"), "{log}");
    for personal in ["AA_00", "AA:00", "aa:00", "Secret"] {
        assert!(!log.contains(personal), "{log}");
    }
    Ok(())
}
