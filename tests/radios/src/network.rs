//! A cable that connects from the first start, turned off and on, then Wi-Fi from its first
//! use: turned on, joined, left and forgotten.

use std::fs;
use std::path::Path;
use std::pin::pin;
use std::process;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use async_io::Timer;
use futures_util::future::{self, Either};
use hearth_wireless::network::{
    Command, Event, Failure, Link, Network, NetworkId, Passphrase, Security, Ssid, State, Wifi,
    Wired, WiredLink, serve,
};

use crate::service::Service;

/// The networks of `hostapd.conf`, and the password they share.
const WPA2: &str = "Hearth WPA2";
const WPA3: &str = "Hearth WPA3";
const HIDDEN: &str = "Hearth hidden";
const PASSWORD: &str = "correct horse battery";
/// A name that no network has.
const NOWHERE: &str = "Hearth nowhere";
/// NetworkManager restarts when this file appears (`xtask/src/vm/guest.rs`).
const RESTART: &str = "/run/hearth/vm-restart-network";
/// NetworkManager joins a known network within seconds of finding it.
const LONG_ENOUGH: Duration = Duration::from_secs(20);
/// The stratum of the time server of the networks, which gives the time of its own clock.
const LOCAL_CLOCK: u32 = 1;
/// systemd-timesyncd asks again half a minute after a question that got no answer.
const CLOCK_TIMEOUT: Duration = Duration::from_secs(90);

pub async fn check() -> Result<()> {
    let (commands, received) = async_channel::unbounded();
    let (reports, events) = async_channel::unbounded();
    let client = serve(received, |event| {
        let _ = reports.try_send(event);
    });
    let checks = join(Service::new(commands, events));
    match future::select(pin!(checks), pin!(client)).await {
        Either::Left((result, _)) => result,
        Either::Right(_) => bail!("the network client stopped"),
    }
}

async fn join(service: Service<Command, Event>) -> Result<()> {
    let name = hostname()?;
    check_cable(&service).await?;
    service.send(Command::SetWifi(true)).await?;
    service.send(Command::Scan(true)).await?;
    let secured = |name: &str| -> Result<NetworkId> {
        Ok(NetworkId {
            ssid: Ssid::new(name)?,
            security: Security::Passphrase,
        })
    };
    let (wpa2, wpa3) = (secured(WPA2)?, secured(WPA3)?);
    wait_wifi(&service, "networks-found", |wifi| {
        [&wpa2, &wpa3]
            .iter()
            .all(|id| find(wifi, id).is_some_and(|network| network.signal.is_some()))
    })
    .await?;

    for (id, what) in [
        (&wpa2, "wrong-wpa2-password-refused"),
        (&wpa3, "wrong-wpa3-password-refused"),
    ] {
        service.send(join_with(id, "not the password")?).await?;
        wait_wifi(&service, what, |wifi| {
            wifi.failure.as_ref().is_some_and(|failure| {
                failure.network == *id && failure.reason == Failure::WrongPassphrase
            })
        })
        .await?;
    }
    service.send(join_with(&wpa2, PASSWORD)?).await?;
    wait_wifi(&service, "wpa2-joined", |wifi| connected(wifi, &wpa2)).await?;
    check_resolver().await?;
    if hostname()? != name {
        bail!("the network named the console");
    }
    println!("check=name-kept");
    wait_clock("clock-follows-network", |time| {
        time.is_some_and(|message| stratum(message) == Some(LOCAL_CLOCK))
    })
    .await?;

    service.send(Command::Disconnect).await?;
    wait_wifi(&service, "network-left", |wifi| wifi.connection.is_none()).await?;
    wait_clock("clock-on-its-own", |time| time.is_none()).await?;
    service
        .stays("network-left-for-good", LONG_ENOUGH, |event| {
            wifi(event).is_none_or(|wifi| wifi.connection.is_some())
        })
        .await?;
    // NetworkManager also stays off a network left until it restarts, whatever its profile
    // says: the profile is what keeps the console off it after.
    if autoconnect(WPA2)? {
        bail!("the network left would be joined again after a restart");
    }
    println!("check=autoconnect-off");
    service.send(join_known(&wpa2)).await?;
    wait_wifi(&service, "left-network-joined", |wifi| {
        connected(wifi, &wpa2)
    })
    .await?;

    // The console goes back to the network it was on, with the password it had.
    for (join, what) in [
        (join_with(&wpa3, PASSWORD)?, "join-cancelled"),
        (
            join_with(&wpa2, "another password")?,
            "new-password-cancelled",
        ),
    ] {
        service.send(join).await?;
        service.send(Command::CancelJoin).await?;
        wait_wifi(&service, "join-under-way", |wifi| {
            wifi.connection
                .as_ref()
                .is_none_or(|connection| connection.link == Link::Connecting)
        })
        .await?;
        wait_wifi(&service, what, |wifi| {
            connected(wifi, &wpa2)
                && wifi.failure.is_none()
                && find(wifi, &wpa3).is_none_or(|network| !network.known)
        })
        .await?;
    }

    service.send(join_with(&wpa3, PASSWORD)?).await?;
    wait_wifi(&service, "wpa3-joined", |wifi| connected(wifi, &wpa3)).await?;

    service.send(Command::Find(Ssid::new(NOWHERE)?)).await?;
    found(&service, "unknown-name-not-found", None).await?;
    let hidden = secured(HIDDEN)?;
    service.send(Command::Find(hidden.ssid.clone())).await?;
    found(&service, "hidden-found", Some(&hidden)).await?;
    service.send(join_with(&hidden, PASSWORD)?).await?;
    wait_wifi(&service, "hidden-joined", |wifi| connected(wifi, &hidden)).await?;

    for id in [&wpa2, &wpa3, &hidden] {
        service.send(Command::Forget(id.clone())).await?;
    }
    wait_wifi(&service, "networks-forgotten", |wifi| {
        wifi.connection.is_none() && wifi.networks.iter().all(|network| !network.known)
    })
    .await?;
    service.send(Command::Scan(false)).await?;
    service.send(Command::SetWifi(false)).await?;
    wait_wifi(&service, "wifi-off", |wifi| !wifi.enabled).await
}

/// The cable that is plugged in from the start.
async fn check_cable(service: &Service<Command, Event>) -> Result<()> {
    let is = |event: &Event, enabled, link| {
        state(event).and_then(|state| state.wired) == Some(Wired { enabled, link })
    };
    let connected = |event: &Event| is(event, true, WiredLink::Connected).then_some(());
    let off = |event: &Event| is(event, false, WiredLink::Disconnected).then_some(());

    let wifi_on = service
        .wait("cable-connected-at-first", |event| {
            connected(event)?;
            Some(wifi(event)?.enabled)
        })
        .await?;
    if wifi_on {
        bail!("Wi-Fi is on at first");
    }
    println!("check=wifi-off-at-first");

    service.send(Command::SetWired(false)).await?;
    service.wait("cable-off", off).await?;
    fs::write(RESTART, "").context(RESTART)?;
    service
        .wait("network-service-gone", |event| {
            matches!(event, Event::State(None)).then_some(())
        })
        .await?;
    service.wait("cable-off-after-restart", off).await?;
    service
        .stays("cable-off-for-good", LONG_ENOUGH, |event| {
            state(event).is_none_or(|state| state.wired.is_some_and(|wired| wired.enabled))
        })
        .await?;

    service.send(Command::SetWired(true)).await?;
    service.wait("cable-on-again", connected).await?;
    // The checks of Wi-Fi go without it.
    service.send(Command::SetWired(false)).await?;
    service.wait("cable-off-again", off).await
}

fn join_with(network: &NetworkId, password: &str) -> Result<Command> {
    Ok(Command::Join {
        network: network.clone(),
        passphrase: Some(Passphrase::new(password).context("test password")?),
    })
}

/// Whether NetworkManager joins a known network by itself, as its own tool tells.
fn autoconnect(name: &str) -> Result<bool> {
    let show = "--get-values connection.autoconnect connection show id";
    match output("nmcli", show.split(' ').chain([name]))?.as_str() {
        "yes" => Ok(true),
        "no" => Ok(false),
        other => bail!("nmcli: {other}"),
    }
}

/// Names go through systemd-resolved, which answers nobody on the network and asks no public
/// server.
async fn check_resolver() -> Result<()> {
    // NetworkManager starts systemd-resolved to give it the servers of the network.
    let stub = Path::new("/run/systemd/resolve/stub-resolv.conf");
    let deadline = Instant::now() + LONG_ENOUGH;
    while !stub.exists() && Instant::now() < deadline {
        Timer::after(Duration::from_millis(200)).await;
    }
    let file = fs::canonicalize("/etc/resolv.conf").context("/etc/resolv.conf")?;
    if file != stub {
        bail!("names go through {}", file.display());
    }
    let resolver = "org.freedesktop.resolve1 /org/freedesktop/resolve1";
    let get = format!("get-property {resolver} org.freedesktop.resolve1.Manager");
    let properties = ["LLMNR", "MulticastDNS", "FallbackDNS"];
    let found = output("busctl", get.split(' ').chain(properties))?;
    if found != "s \"no\"\ns \"no\"\na(iiay) 0" {
        bail!("systemd-resolved: {found}");
    }
    println!("check=resolver-private");
    Ok(())
}

/// Waits for what systemd-timesyncd, which the shell starts and stops, tells of the last
/// answer of a time server: none while it does not run.
async fn wait_clock(what: &str, holds: impl Fn(Option<&str>) -> bool) -> Result<()> {
    let get = "--auto-start=no get-property org.freedesktop.timesync1 /org/freedesktop/timesync1 \
               org.freedesktop.timesync1.Manager NTPMessage";
    let deadline = Instant::now() + CLOCK_TIMEOUT;
    loop {
        let message = output("busctl", get.split_whitespace());
        if holds(message.as_deref().ok()) {
            println!("check={what}");
            return Ok(());
        }
        if Instant::now() > deadline {
            bail!("{what}: {message:?}");
        }
        Timer::after(Duration::from_millis(500)).await;
    }
}

/// The distance of the server to a reference clock, 0 before any answer: the fourth value
/// of the message, after its signature.
fn stratum(message: &str) -> Option<u32> {
    message.split(' ').nth(4)?.parse().ok()
}

fn hostname() -> Result<String> {
    fs::read_to_string("/proc/sys/kernel/hostname").context("hostname")
}

fn output<'a>(program: &str, arguments: impl Iterator<Item = &'a str>) -> Result<String> {
    let output = process::Command::new(program)
        .args(arguments)
        .output()
        .with_context(|| program.to_owned())?;
    if !output.status.success() {
        bail!("{program}: {}", String::from_utf8_lossy(&output.stderr));
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

/// Waits for the end of a search by name.
async fn found(
    service: &Service<Command, Event>,
    what: &str,
    expected: Option<&NetworkId>,
) -> Result<()> {
    let network = service
        .wait(what, |event| match event {
            Event::Found { network, .. } => Some(network.clone()),
            _ => None,
        })
        .await?;
    if network.as_ref() != expected {
        bail!("{what}: found {network:?}");
    }
    Ok(())
}

fn join_known(network: &NetworkId) -> Command {
    Command::Join {
        network: network.clone(),
        passphrase: None,
    }
}

fn state(event: &Event) -> Option<&State> {
    match event {
        Event::State(state) => state.as_ref(),
        _ => None,
    }
}

fn wifi(event: &Event) -> Option<&Wifi> {
    state(event)?.wifi.as_ref()
}

fn find<'a>(wifi: &'a Wifi, id: &NetworkId) -> Option<&'a Network> {
    wifi.networks.iter().find(|network| network.id == *id)
}

/// Joined and kept: NetworkManager will join it by itself from now on.
fn connected(wifi: &Wifi, id: &NetworkId) -> bool {
    find(wifi, id).is_some_and(|network| network.known)
        && wifi.connection.as_ref().is_some_and(|connection| {
            connection.network == *id && connection.link == Link::Connected
        })
}

async fn wait_wifi(
    service: &Service<Command, Event>,
    what: &str,
    holds: impl Fn(&Wifi) -> bool,
) -> Result<()> {
    service
        .wait(what, |event| wifi(event).is_some_and(&holds).then_some(()))
        .await
}
