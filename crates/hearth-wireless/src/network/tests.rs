//! The client against a fake NetworkManager, on a private bus.

use std::cell::Cell;
use std::pin::pin;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::Sender;
use async_io::Timer;
use futures_util::StreamExt;
use futures_util::future::{Either, select};
use hearth_test_inputplumber::SystemBus;
use hearth_test_networkmanager::{EAP, FakeNetworkManager, Outcome, PSK, SAE};
use tempfile::TempDir;
use zbus::connection::Builder;
use zbus::fdo::MonitoringProxy;
use zbus::{MatchRule, MessageStream};

use super::bus;
use super::client::serve_through;
use super::model::Limits;
use super::*;
use crate::test_log::Log;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const TIMEOUT: Duration = Duration::from_secs(10);
/// Longer than the client gathers changes.
const QUIET: Duration = Duration::from_millis(300);

/// The shell's side of a client.
struct Shell {
    commands: Sender<Command>,
    events: Receiver<Event>,
    bus: SystemBus,
    log: Log,
    _dir: TempDir,
}

const LIMITS: Limits = Limits {
    join: TIMEOUT,
    results: Duration::from_millis(50),
};

/// Runs a client on a thread of its own, until the sender is dropped.
fn client(address: &str, limits: Limits, log: &Log) -> (Sender<Command>, Receiver<Event>) {
    let (commands, receiver) = async_channel::unbounded();
    let (sender, events) = mpsc::channel();
    let address = address.to_owned();
    let log = log.clone();
    thread::spawn(move || {
        let _guard = log.record();
        async_io::block_on(serve_through(
            async || Builder::address(address.as_str()).build().await,
            Duration::from_millis(50),
            limits,
            receiver,
            |event| {
                // The test may have ended.
                let _ = sender.send(event);
            },
        ));
    });
    (commands, events)
}

impl Shell {
    fn start() -> Result<Shell> {
        Shell::start_with(LIMITS)
    }

    fn start_with(limits: Limits) -> Result<Shell> {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let log = Log::default();
        let (commands, events) = client(bus.address(), limits, &log);
        Ok(Shell {
            commands,
            events,
            bus,
            log,
            _dir: dir,
        })
    }

    /// Ends the client and starts another one.
    fn restart(&mut self) {
        (self.commands, self.events) = client(self.bus.address(), LIMITS, &self.log);
    }

    /// Starts a client and a NetworkManager with these networks in range.
    fn with(networks: &[(&str, u32, Outcome)]) -> Result<(Shell, FakeNetworkManager)> {
        let shell = Shell::start()?;
        let manager = FakeNetworkManager::start(shell.bus.address())?;
        for (ssid, security, outcome) in networks {
            manager.access_point(ssid, 60, *security)?;
            manager.set_outcome(ssid, *outcome);
        }
        shell.until_wifi(|wifi| wifi.networks.len() == networks.len())?;
        Ok((shell, manager))
    }

    fn ask(&self, command: Command) -> Result {
        Ok(self.commands.try_send(command)?)
    }

    fn join(&self, network: &NetworkId, passphrase: Option<&str>) -> Result {
        let passphrase = passphrase.map(Passphrase::new).transpose()?;
        self.ask(Command::Join {
            network: network.clone(),
            passphrase,
        })
    }

    /// Waits for a state; a refusal is an error.
    fn until(&self, wanted: impl Fn(&Option<State>) -> bool) -> Result<Option<State>> {
        let deadline = Instant::now() + TIMEOUT;
        let mut last = None;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left) {
                Ok(Event::State(state)) if wanted(&state) => return Ok(state),
                Ok(Event::State(state)) => last = state,
                Ok(refused) => return Err(format!("{refused:?}").into()),
                Err(error) => return Err(format!("{error}, last state: {last:#?}").into()),
            }
        }
    }

    fn until_wifi(&self, wanted: impl Fn(&Wifi) -> bool) -> Result<Wifi> {
        let state = self.until(|state| wifi(state).is_some_and(&wanted))?;
        Ok(state.and_then(|state| state.wifi).ok_or("no Wi-Fi")?)
    }

    fn until_connected(&self, network: &NetworkId) -> Result<Wifi> {
        self.until_wifi(|wifi| {
            let connected = Connection {
                network: network.clone(),
                link: Link::Connected,
            };
            wifi.connection == Some(connected) && is_known(wifi, network)
        })
    }

    fn until_failure(&self) -> Result<(Wifi, Failure)> {
        let wifi = self.until_wifi(|wifi| wifi.failure.is_some())?;
        let reason = wifi.failure.as_ref().ok_or("no failure")?.reason;
        Ok((wifi, reason))
    }

    fn until_found(&self) -> Result<Option<NetworkId>> {
        loop {
            match self.events.recv_timeout(TIMEOUT)? {
                Event::Found { network, .. } => return Ok(network),
                Event::State(_) => {}
                refused => return Err(format!("{refused:?}").into()),
            }
        }
    }

    fn until_refused(&self) -> Result<Refusal> {
        loop {
            if let Event::Refused(_, refusal) = self.events.recv_timeout(TIMEOUT)? {
                return Ok(refusal);
            }
        }
    }

    /// Checks that nothing is reported for a while.
    fn stays_quiet(&self) -> Result {
        match self.events.recv_timeout(QUIET) {
            Err(RecvTimeoutError::Timeout) => Ok(()),
            event => Err(format!("{event:?}").into()),
        }
    }
}

fn wifi(state: &Option<State>) -> Option<&Wifi> {
    state.as_ref()?.wifi.as_ref()
}

fn wired(state: &Option<State>) -> Option<Wired> {
    state.as_ref()?.wired
}

fn is_known(wifi: &Wifi, network: &NetworkId) -> bool {
    wifi.networks.iter().any(|it| it.id == *network && it.known)
}

fn network(ssid: &str, security: Security) -> Result<NetworkId> {
    Ok(NetworkId {
        ssid: Ssid::new(ssid)?,
        security,
    })
}

/// Waits for something in the fake that nothing reports.
fn eventually(mut done: impl FnMut() -> bool) -> Result {
    let deadline = Instant::now() + TIMEOUT;
    while !done() {
        if Instant::now() > deadline {
            return Err("it did not happen".into());
        }
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

const HOME: (&str, u32, Outcome) = ("Home", PSK, Outcome::Works(Some("right password")));

/// A console that knows "Home", and is connected to it.
fn at_home() -> Result<(Shell, FakeNetworkManager, NetworkId)> {
    let (shell, manager) = Shell::with(&[HOME])?;
    let home = network("Home", Security::Passphrase)?;
    shell.join(&home, Some("right password"))?;
    shell.until_connected(&home)?;
    Ok((shell, manager, home))
}

#[test]
fn networkmanager_may_be_absent_start_late_and_restart() -> Result {
    let shell = Shell::start()?;
    assert_eq!(shell.until(|_| true)?, None);
    shell.ask(Command::SetWifi(false))?;
    assert_eq!(shell.until_refused()?, Refusal::Unavailable);

    let manager = FakeNetworkManager::start(shell.bus.address())?;
    manager.access_point("Home", 60, PSK)?;
    manager.set_outcome("Home", HOME.2);
    shell.until_wifi(|wifi| wifi.networks.len() == 1)?;
    let home = network("Home", Security::Passphrase)?;
    shell.join(&home, Some("right password"))?;
    shell.until_connected(&home)?;

    let stopped = manager.stop()?;
    shell.until(Option::is_none)?;
    let manager = stopped.start(shell.bus.address())?;
    shell.until_connected(&home)?;
    shell.ask(Command::Disconnect)?;
    shell.until_wifi(|wifi| wifi.connection.is_none())?;
    eventually(|| manager.calls("DeactivateConnection") == 1)
}

#[test]
fn networkmanager_is_asked_to_start() -> Result {
    let mut shell = Shell::start()?;
    let monitor = Builder::address(shell.bus.address()).build();
    let monitor = async_io::block_on(monitor)?;
    let rule = MatchRule::builder().member("StartServiceByName").build()?;
    async_io::block_on(async {
        MonitoringProxy::new(&monitor)
            .await?
            .become_monitor(&[rule], 0)
            .await
    })?;
    // The bus also tells the monitor that it lost its name.
    let mut calls = pin!(MessageStream::from(monitor).filter_map(async |message| {
        let (name, _): (String, u32) = message.ok()?.body().deserialize().ok()?;
        Some(name)
    }));
    shell.restart();
    let asked = select(calls.next(), Timer::after(TIMEOUT));
    match async_io::block_on(asked) {
        Either::Left((name, _)) => assert_eq!(name.as_deref(), Some(bus::NAME)),
        Either::Right(_) => return Err("nobody asked for a service".into()),
    }
    Ok(())
}

#[test]
fn networks_are_joined_and_then_known() -> Result {
    for (security, passphrase, key_management) in [
        (0, None, None),
        (PSK, Some("a password"), Some("wpa-psk")),
        (PSK | SAE, Some("a password"), Some("wpa-psk")),
        (SAE, Some("a password"), Some("sae")),
    ] {
        let (shell, manager) = Shell::with(&[("Net", security, Outcome::Works(passphrase))])?;
        let kind = match passphrase {
            Some(_) => Security::Passphrase,
            None => Security::Open,
        };
        let net = network("Net", kind)?;
        shell.join(&net, passphrase)?;
        let wifi = shell.until_connected(&net)?;
        assert_eq!(wifi.failure, None);
        assert_eq!(manager.profiles(), [(passphrase.map(str::to_owned), true)]);
        let written: Option<String> = manager.setting("802-11-wireless-security", "key-mgmt");
        assert_eq!(written.as_deref(), key_management);
        for (section, key) in [
            ("ipv4", "dhcp-timeout"),
            ("ipv6", "dhcp-timeout"),
            ("ipv6", "ra-timeout"),
        ] {
            assert_eq!(manager.setting(section, key), Some(20), "{section} {key}");
        }
    }
    Ok(())
}

#[test]
fn a_hidden_network_is_joined_by_name() -> Result {
    for (security, kind, passphrase) in [
        (PSK, Security::Passphrase, Some("right password")),
        (0, Security::Open, None),
    ] {
        for gone in [false, true] {
            let (shell, manager) = Shell::with(&[])?;
            manager.hide("Secret", security);
            manager.set_outcome("Secret", Outcome::Works(passphrase));
            shell.ask(Command::Find(Ssid::new("Secret")?))?;
            let secret = shell.until_found()?.ok_or("not found")?;
            assert_eq!(secret, network("Secret", kind)?);
            if gone {
                // The time to type a password.
                manager.clear_access_points()?;
                shell.until_wifi(|wifi| wifi.networks.is_empty())?;
            }
            shell.join(&secret, passphrase)?;
            shell.until_connected(&secret)?;
            assert_eq!(manager.setting("802-11-wireless", "hidden"), Some(true));
        }
    }
    Ok(())
}

#[test]
fn a_changed_password_leaves_a_hidden_network_hidden() -> Result {
    let (shell, manager) = Shell::with(&[])?;
    manager.hide("Secret", PSK);
    manager.set_outcome("Secret", Outcome::Works(Some("right password")));
    shell.ask(Command::Find(Ssid::new("Secret")?))?;
    let secret = shell.until_found()?.ok_or("not found")?;
    shell.join(&secret, Some("right password"))?;
    shell.until_connected(&secret)?;

    // Another client has not searched for it.
    let mut shell = shell;
    shell.restart();
    shell.until_connected(&secret)?;
    manager.set_outcome("Secret", Outcome::Works(Some("new password")));
    shell.join(&secret, Some("new password"))?;
    let new = [(Some("new password".to_owned()), true)];
    eventually(|| manager.profiles() == new)?;
    assert_eq!(manager.setting("802-11-wireless", "hidden"), Some(true));
    Ok(())
}

#[test]
fn a_name_that_nobody_has_is_not_found() -> Result {
    let (shell, manager) = Shell::with(&[HOME])?;
    shell.ask(Command::Find(Ssid::new("Nowhere")?))?;
    assert_eq!(shell.until_found()?, None);
    assert_eq!(manager.calls("RequestScan"), 2);
    assert_eq!(manager.calls("AddAndActivateConnection2"), 0);

    // A network that announces its name needs no search.
    let scans = manager.calls("RequestScan");
    shell.ask(Command::Find(Ssid::new("Home")?))?;
    let home = network("Home", Security::Passphrase)?;
    assert_eq!(shell.until_found()?, Some(home));
    assert_eq!(manager.calls("RequestScan"), scans);

    shell.ask(Command::Find(Ssid::new("Nowhere")?))?;
    shell.ask(Command::CancelJoin)?;
    while shell.events.recv_timeout(QUIET).is_ok() {}
    shell.stays_quiet()
}

#[test]
fn a_network_that_does_not_work_is_not_kept() -> Result {
    let right = Outcome::Works(Some("right password"));
    for (outcome, expected) in [
        (right, Failure::WrongPassphrase),
        (Outcome::Fails(53), Failure::OutOfRange),
        (Outcome::Fails(5), Failure::NoAddress),
        (Outcome::Fails(17), Failure::NoAddress),
        (Outcome::Fails(11), Failure::Other),
    ] {
        let (shell, manager) = Shell::with(&[("Net", PSK, outcome)])?;
        let net = network("Net", Security::Passphrase)?;
        shell.join(&net, Some("wrong password"))?;
        let (wifi, reason) = shell.until_failure()?;
        assert_eq!(reason, expected);
        assert_eq!(wifi.connection, None);
        assert!(!is_known(&wifi, &net));
        eventually(|| manager.profiles().is_empty())?;
        assert_eq!(manager.calls("Save"), 0);

        manager.set_outcome("Net", right);
        shell.join(&net, Some("right password"))?;
        assert_eq!(shell.until_connected(&net)?.failure, None);
    }
    Ok(())
}

#[test]
fn a_changed_password_replaces_the_former_one_once_it_works() -> Result {
    let (shell, manager, home) = at_home()?;
    manager.set_outcome("Home", Outcome::Works(Some("new password")));
    let old = [(Some("right password".to_owned()), true)];

    shell.join(&home, None)?;
    let (wifi, reason) = shell.until_failure()?;
    assert_eq!(reason, Failure::WrongPassphrase);
    assert!(is_known(&wifi, &home));

    shell.join(&home, Some("mistyped password"))?;
    shell.until_wifi(|wifi| wifi.failure.is_none())?;
    let (wifi, reason) = shell.until_failure()?;
    assert_eq!(reason, Failure::WrongPassphrase);
    assert!(is_known(&wifi, &home));
    eventually(|| manager.profiles() == old)?;

    shell.join(&home, Some("new password"))?;
    shell.until_connected(&home)?;
    let new = [(Some("new password".to_owned()), true)];
    eventually(|| manager.profiles() == new)
}

#[test]
fn automatic_connections_fail_silently() -> Result {
    let (shell, manager, home) = at_home()?;
    for outcome in [Outcome::Fails(53), Outcome::Works(Some("another password"))] {
        manager.set_outcome("Home", outcome);
        manager.autoconnect()?;
        let wifi = shell.until_wifi(|wifi| wifi.connection.is_none())?;
        assert_eq!(wifi.failure, None);
        assert!(is_known(&wifi, &home));
        manager.set_outcome("Home", HOME.2);
        manager.autoconnect()?;
        shell.until_connected(&home)?;
    }
    Ok(())
}

#[test]
fn a_network_left_is_not_joined_again_by_itself() -> Result {
    let (shell, manager, home) = at_home()?;
    shell.ask(Command::Disconnect)?;
    let wifi = shell.until_wifi(|wifi| wifi.connection.is_none())?;
    assert!(is_known(&wifi, &home));
    eventually(|| manager.calls("DeactivateConnection") == 1)?;
    manager.autoconnect()?;
    shell.stays_quiet()?;

    // The password is still there, and joining it makes it automatic again.
    shell.join(&home, None)?;
    shell.until_connected(&home)?;
    eventually(|| manager.setting("connection", "autoconnect") == Some(true))?;
    let saved = [(Some("right password".to_owned()), true)];
    assert_eq!(manager.profiles(), saved);

    manager.deny("Update2");
    shell.ask(Command::Disconnect)?;
    assert_eq!(shell.until_refused()?, Refusal::Denied);
    shell.until_connected(&home)?;
    assert_eq!(manager.calls("DeactivateConnection"), 1);
    Ok(())
}

#[test]
fn a_join_shows_at_once_and_can_be_called_off() -> Result {
    let (shell, manager) = Shell::with(&[("Slow", PSK, Outcome::Hangs)])?;
    let slow = network("Slow", Security::Passphrase)?;
    shell.join(&slow, Some("any password"))?;
    let wifi = shell.until_wifi(|wifi| wifi.connection.is_some())?;
    let connecting = Connection {
        network: slow.clone(),
        link: Link::Connecting,
    };
    assert_eq!(wifi.connection, Some(connecting));
    assert!(!is_known(&wifi, &slow));
    shell.ask(Command::CancelJoin)?;
    let wifi = shell.until_wifi(|wifi| wifi.connection.is_none())?;
    assert_eq!(wifi.failure, None);
    eventually(|| manager.profiles().is_empty())
}

#[test]
fn a_changed_password_called_off_leaves_the_former_one() -> Result {
    let (shell, manager, home) = at_home()?;
    manager.set_outcome("Home", Outcome::Hangs);
    shell.join(&home, Some("new password"))?;
    eventually(|| manager.profiles().len() == 2)?;
    shell.ask(Command::CancelJoin)?;
    let old = [(Some("right password".to_owned()), true)];
    eventually(|| manager.profiles() == old)?;
    let wifi = shell.until_wifi(|wifi| wifi.connection.is_none())?;
    assert!(is_known(&wifi, &home));
    assert_eq!(wifi.failure, None);
    assert_ne!(manager.setting("connection", "autoconnect"), Some(false));

    // Once joined, there is nothing to call off.
    manager.set_outcome("Home", HOME.2);
    shell.join(&home, None)?;
    shell.until_connected(&home)?;
    while shell.events.recv_timeout(QUIET).is_ok() {}
    shell.ask(Command::CancelJoin)?;
    shell.stays_quiet()
}

#[test]
fn a_join_that_takes_too_long_fails_and_leaves_nothing() -> Result {
    let shell = Shell::start_with(Limits {
        join: QUIET,
        ..LIMITS
    })?;
    let manager = FakeNetworkManager::start(shell.bus.address())?;
    manager.access_point("Slow", 60, PSK)?;
    manager.set_outcome("Slow", Outcome::Hangs);
    shell.until_wifi(|wifi| wifi.networks.len() == 1)?;
    let slow = network("Slow", Security::Passphrase)?;
    shell.join(&slow, Some("any password"))?;
    let (wifi, reason) = shell.until_failure()?;
    assert_eq!(reason, Failure::Other);
    assert_eq!(wifi.connection, None);
    eventually(|| manager.profiles().is_empty())
}

#[test]
fn a_network_joined_while_the_shell_restarts_is_kept() -> Result {
    let (mut shell, manager) = Shell::with(&[("Slow", PSK, Outcome::Hangs)])?;
    let slow = network("Slow", Security::Passphrase)?;
    shell.join(&slow, Some("right password"))?;
    eventually(|| !manager.profiles().is_empty())?;
    shell.restart();
    shell.until_wifi(|wifi| wifi.connection.is_some())?;
    manager.resume("Slow", HOME.2)?;
    shell.until_connected(&slow)?;
    Ok(())
}

#[test]
fn a_failure_shows_after_a_switch_from_another_network() -> Result {
    let (shell, manager, home) = at_home()?;
    manager.access_point("Cafe", 60, PSK)?;
    manager.set_outcome("Cafe", Outcome::Works(Some("right password")));
    let cafe = network("Cafe", Security::Passphrase)?;
    shell.until_wifi(|wifi| wifi.networks.len() == 2)?;
    shell.join(&cafe, Some("wrong password"))?;
    shell.until_failure()?;
    // NetworkManager goes back to the network it knows.
    manager.autoconnect()?;
    let failure = shell.until_connected(&home)?.failure.ok_or("no failure")?;
    assert_eq!(failure.network, cafe);
    Ok(())
}

#[test]
fn a_known_network_is_forgotten_and_left() -> Result {
    let (shell, manager, home) = at_home()?;
    shell.ask(Command::Forget(home.clone()))?;
    let wifi = shell.until_wifi(|wifi| !is_known(wifi, &home))?;
    assert_eq!((wifi.connection, wifi.failure), (None, None));
    assert_eq!(manager.profiles(), []);
    Ok(())
}

#[test]
fn a_cancelled_join_is_not_refused_later() -> Result {
    let networks = [
        ("Home", PSK, Outcome::Works(None)),
        ("Office", EAP, Outcome::Hangs),
    ];
    let (shell, manager) = Shell::with(&networks)?;
    manager.deny("AddAndActivateConnection2");
    let paused = manager.pause();
    let home = network("Home", Security::Passphrase)?;
    shell.join(&home, Some("correct horse"))?;
    shell.ask(Command::CancelJoin)?;
    let office = network("Office", Security::Enterprise)?;
    shell.join(&office, None)?;
    drop(paused);
    assert_eq!(shell.until_refused()?, Refusal::Unsupported);
    assert_eq!(manager.calls("AddAndActivateConnection2"), 1);
    Ok(())
}

#[test]
fn joins_that_cannot_work_are_refused() -> Result {
    let (shell, manager) = Shell::with(&[HOME, ("Work", EAP, Outcome::Hangs)])?;
    let home = network("Home", Security::Passphrase)?;
    shell.join(&home, None)?;
    assert_eq!(shell.until_refused()?, Refusal::PassphraseNeeded);
    shell.join(&network("Work", Security::Enterprise)?, None)?;
    assert_eq!(shell.until_refused()?, Refusal::Unsupported);
    shell.join(&network("Gone", Security::Open)?, None)?;
    assert_eq!(shell.until_refused()?, Refusal::OutOfRange);

    manager.deny("AddAndActivateConnection2");
    shell.join(&home, Some("right password"))?;
    assert_eq!(shell.until_refused()?, Refusal::Denied);
    shell.until_wifi(|wifi| wifi.connection.is_none())?;

    shell.ask(Command::SetWifi(false))?;
    shell.until_wifi(|wifi| !wifi.enabled)?;
    shell.join(&home, Some("right password"))?;
    assert_eq!(shell.until_refused()?, Refusal::Unavailable);
    Ok(())
}

#[test]
fn the_radio_and_its_hardware_switch_are_told_apart() -> Result {
    let (shell, manager) = Shell::with(&[])?;
    manager.set_hardware_switch(false)?;
    assert!(shell.until_wifi(|wifi| wifi.hardware_blocked)?.enabled);
    manager.set_hardware_switch(true)?;
    shell.until_wifi(|wifi| !wifi.hardware_blocked)?;
    shell.ask(Command::SetWifi(false))?;
    assert!(!shell.until_wifi(|wifi| !wifi.enabled)?.hardware_blocked);
    shell.ask(Command::SetWifi(true))?;
    shell.until_wifi(|wifi| wifi.enabled)?;

    // The last word wins, however fast it comes.
    shell.ask(Command::SetWifi(false))?;
    shell.ask(Command::SetWifi(true))?;
    eventually(|| manager.calls("Set") == 4)?;
    while shell.events.recv_timeout(QUIET).is_ok() {}
    shell.ask(Command::SetWifi(false))?;
    shell.until_wifi(|wifi| !wifi.enabled)?;
    Ok(())
}

#[test]
fn the_wired_connection_is_one_profile_turned_on_and_off() -> Result {
    let (shell, manager) = Shell::with(&[])?;
    let until = |enabled, link| shell.until(|state| wired(state) == Some(Wired { enabled, link }));
    manager.plug_cable()?;
    until(false, WiredLink::Disconnected)?;

    // Asked twice, it is still one profile.
    shell.ask(Command::SetWired(true))?;
    shell.ask(Command::SetWired(true))?;
    until(true, WiredLink::Disconnected)?;
    manager.plug_cable()?;
    until(true, WiredLink::Connected)?;
    assert_eq!(manager.calls("AddConnection2"), 1);
    assert_eq!(manager.profiles(), [(None, true)]);

    shell.ask(Command::SetWired(false))?;
    until(false, WiredLink::Disconnected)?;
    assert_eq!(manager.profiles(), []);
    Ok(())
}

#[test]
fn it_scans_only_while_the_page_is_open() -> Result {
    let (shell, manager) = Shell::with(&[HOME])?;
    assert_eq!(manager.calls("RequestScan"), 0);
    shell.ask(Command::Scan(true))?;
    eventually(|| manager.calls("RequestScan") >= 3)?;
    shell.ask(Command::Scan(false))?;
    // The refusal shows that the end of the scans was read.
    shell.join(&network("Home", Security::Passphrase)?, None)?;
    shell.until_refused()?;
    thread::sleep(Duration::from_millis(20));
    let scans = manager.calls("RequestScan");
    thread::sleep(Duration::from_millis(150));
    assert_eq!(manager.calls("RequestScan"), scans);
    Ok(())
}

#[test]
fn a_crowd_of_networks_is_reported_without_a_flood() -> Result {
    let shell = Shell::start()?;
    let manager = FakeNetworkManager::start(shell.bus.address())?;
    let mut access_points = Vec::new();
    for index in 0..80_u8 {
        let ssid = format!("Network {index:02}");
        // Two access points make one network.
        access_points.push(manager.access_point(&ssid, index, PSK)?);
        access_points.push(manager.access_point(&ssid, 5, PSK | SAE)?);
    }
    let reports = Cell::new(0);
    let wifi = shell.until_wifi(|wifi| {
        reports.set(reports.get() + 1);
        wifi.networks.len() == 80
    })?;
    assert!(reports.get() < 40, "{} reports", reports.get());
    let networks = wifi.networks;
    assert!(networks.is_sorted_by(|a, b| a.signal >= b.signal));
    assert_eq!(networks[0].signal, Some(Signal::Good));
    assert_eq!(networks[79].signal, Some(Signal::Weak));
    while shell.events.recv_timeout(QUIET).is_ok() {}

    for access_point in access_points.iter().step_by(2).take(28) {
        for strength in [10, 25, 31, 28] {
            manager.set_strength(access_point, strength)?;
        }
    }
    shell.stays_quiet()
}

#[test]
fn a_weak_access_point_does_not_lower_the_protection_of_a_network() -> Result {
    let password = Some("a password");
    let home = network("Home", Security::Passphrase)?;
    // Each access point with its strength.
    for (access_points, expected) in [
        ([(60, SAE), (30, PSK)], "sae"),
        ([(60, SAE), (60, PSK)], "sae"),
        ([(60, SAE), (30, PSK | SAE)], "sae"),
        ([(30, SAE), (60, PSK | SAE)], "wpa-psk"),
        ([(30, SAE), (60, PSK)], "wpa-psk"),
    ] {
        let (shell, manager) = Shell::with(&[])?;
        for (strength, security) in access_points {
            manager.access_point("Home", strength, security)?;
        }
        manager.set_outcome("Home", Outcome::Works(password));
        shell.until_wifi(|wifi| {
            let signal = wifi.networks.first().and_then(|it| it.signal);
            signal == Some(Signal::Fair)
        })?;
        shell.join(&home, password)?;
        shell.until_connected(&home)?;
        let written: Option<String> = manager.setting("802-11-wireless-security", "key-mgmt");
        assert_eq!(written.as_deref(), Some(expected), "{access_points:?}");
    }
    Ok(())
}

#[test]
fn a_network_joined_over_wpa3_stays_so_with_another_password() -> Result {
    let password = |text| Outcome::Works(Some(text));
    let (shell, manager) = Shell::with(&[("Home", SAE, password("old password"))])?;
    let home = network("Home", Security::Passphrase)?;
    shell.join(&home, Some("old password"))?;
    shell.until_connected(&home)?;

    // In range of an access point for WPA2 only, it is joined neither with a new password nor
    // with the one it has.
    let calls = || manager.calls("AddAndActivateConnection2") + manager.calls("ActivateConnection");
    let before = calls();
    manager.clear_access_points()?;
    shell.until_wifi(|wifi| wifi.networks.iter().all(|it| it.signal.is_none()))?;
    manager.access_point("Home", 60, PSK)?;
    shell.until_wifi(|wifi| wifi.networks.iter().any(|it| it.signal.is_some()))?;
    for password in [Some("new password"), None] {
        shell.join(&home, password)?;
        assert_eq!(shell.until_refused()?, Refusal::LessProtected);
    }
    assert_eq!(calls(), before);

    // In range of an access point for both, then of none.
    let key_management = || manager.setting::<String>("802-11-wireless-security", "key-mgmt");
    for (new, security) in [("password 1", Some(PSK | SAE)), ("password 2", None)] {
        manager.clear_access_points()?;
        shell.until_wifi(|wifi| wifi.networks.iter().all(|it| it.signal.is_none()))?;
        if let Some(security) = security {
            manager.access_point("Home", 60, security)?;
            shell.until_wifi(|wifi| wifi.networks.iter().any(|it| it.signal.is_some()))?;
        }
        manager.set_outcome("Home", password(new));
        shell.join(&home, Some(new))?;
        let saved = [(Some(new.to_owned()), true)];
        eventually(|| manager.profiles() == saved)?;
        assert_eq!(key_management().as_deref(), Some("sae"), "{new}");
    }
    Ok(())
}

#[test]
fn a_hidden_network_found_over_wpa3_is_joined_so_once_out_of_sight() -> Result {
    let (shell, manager) = Shell::with(&[])?;
    manager.hide("Secret", SAE);
    manager.set_outcome("Secret", Outcome::Works(Some("a password")));
    shell.ask(Command::Find(Ssid::new("Secret")?))?;
    let secret = shell.until_found()?.ok_or("not found")?;
    manager.clear_access_points()?;
    shell.until_wifi(|wifi| wifi.networks.is_empty())?;
    shell.join(&secret, Some("a password"))?;
    shell.until_connected(&secret)?;
    let written: Option<String> = manager.setting("802-11-wireless-security", "key-mgmt");
    assert_eq!(written.as_deref(), Some("sae"));
    Ok(())
}

/// A console that knows "Home" by many profiles, and is not connected to it.
fn with_copies() -> Result<(
    Shell,
    FakeNetworkManager,
    NetworkId,
    Vec<zbus::OwnedObjectPath>,
)> {
    let (shell, manager, home) = at_home()?;
    shell.ask(Command::Disconnect)?;
    shell.until_wifi(|wifi| wifi.connection.is_none())?;
    let copies = manager.copy_profile(8)?;
    // The time to read them.
    while shell.events.recv_timeout(QUIET).is_ok() {}
    Ok((shell, manager, home, copies))
}

#[test]
fn a_profile_already_gone_does_not_keep_a_network_known() -> Result {
    let (shell, manager, home, copies) = with_copies()?;
    for gone in &copies[..4] {
        manager.lose_profile(gone);
    }
    shell.ask(Command::Forget(home.clone()))?;
    shell.until_wifi(|wifi| !is_known(wifi, &home))?;
    assert_eq!(manager.profiles(), []);
    // It is no failure either.
    shell.stays_quiet()
}

#[test]
fn a_profile_that_stays_is_a_failure_which_spares_no_other() -> Result {
    let (shell, manager, home, copies) = with_copies()?;
    manager.lock_profile(&copies[0]);
    shell.ask(Command::Forget(home))?;
    assert_eq!(shell.until_refused()?, Refusal::Denied);
    assert_eq!(manager.profiles().len(), 1);
    Ok(())
}

#[test]
fn the_log_holds_neither_names_nor_passwords() -> Result {
    let (shell, manager, home) = at_home()?;
    shell.join(&home, Some("wrong password"))?;
    shell.until_failure()?;
    shell.ask(Command::Find(Ssid::new("Nowhere")?))?;
    shell.until_found()?;
    manager.deny("AddAndActivateConnection2");
    shell.join(&home, Some("right password"))?;
    shell.until_refused()?;
    let log = shell.log.text();
    assert!(log.contains("NetworkManager refused"), "{log}");
    for personal in ["Home", "Nowhere", "password"] {
        assert!(!log.contains(personal), "{log}");
    }
    let bytes = format!("{:?}", "Home".as_bytes());
    assert!(!log.contains(&bytes), "{log}");
    Ok(())
}
