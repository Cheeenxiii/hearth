//! The life of a console on each output size: the boot scene while the
//! library opens, home, a shell that goes and the next one, and the boot
//! scene again at a shutdown.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use hearth_test_inputplumber::SystemBus;

use crate::shell_screens::engine::Engine;
use crate::shell_screens::layout::{Frame, Home};
use crate::shell_screens::logind::FakeLogind;
use crate::shell_screens::{
    OUTPUT, STILL, ServiceContract, Session, TIMEOUT, await_capture, fixture, logged, qml_warnings,
    read_log, wait_until,
};

const GAMES: usize = 3;
/// More than a shell takes to show its first frame, once connected.
const FIRST_FRAME: Duration = Duration::from_secs(1);

/// Captures the life of a console on each of `sizes`; returns what the checks
/// found.
pub fn capture(
    bin: &Path,
    bus: &SystemBus,
    engine: &Engine,
    work: &Path,
    games_dir: &Path,
    out: &Path,
    sizes: &[(u32, u32)],
) -> Result<Vec<String>> {
    let data = games_dir.join("lifecycle/data");
    let catalog = games_dir.join("lifecycle/catalog");
    fixture::create(&data, &catalog, GAMES)?;
    let out = out.join("lifecycle");
    fs::create_dir_all(&out)?;
    let mut failures = Vec::new();
    for (width, height) in sizes {
        let size = format!("{width}x{height}");
        let runtime = work.join(format!("run-lifecycle-{size}"));
        fs::create_dir(&runtime)?;
        fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700))?;
        let session = Session {
            bin,
            runtime: &runtime,
            out: &out,
            name: &size,
            bus,
            left_alone: false,
        };
        let found = live(&session, engine, &data, &catalog)
            .with_context(|| format!("lifecycle at {size}"))?;
        failures.extend(
            found
                .into_iter()
                .map(|failure| format!("lifecycle at {size}: {failure}")),
        );
    }
    Ok(failures)
}

fn live(session: &Session, engine: &Engine, data: &Path, catalog: &Path) -> Result<Vec<String>> {
    let logind = FakeLogind::start(session.bus.address())?;
    let _compositor = session.start_compositor()?;
    let notify = session.notification_socket()?;
    let capture = |screen: &str, shows: fn(&Home, &Frame) -> bool| {
        let path = session.out.join(format!("{}-{screen}.png", session.name));
        await_capture(&session.control(), OUTPUT, &path, STILL, &|frame| {
            shows(&Home::new(frame), frame)
        })
        .with_context(|| format!("waiting for {screen}"))
    };

    // The first shell: the library opens once the engines are read.
    let held = engine.hold_manifests(&session.runtime.join("engines"))?;
    let log = session.log_path("first-shell");
    let shell = session.start_shell(data, catalog, held.dir(), &log)?;
    capture("boot", Home::shows_boot_scene)?;
    let mut contract = ServiceContract::default();
    contract.read(&notify, &log)?;
    ensure!(
        contract == ServiceContract::default(),
        "the boot scene counts as home: {contract:?}"
    );
    held.release(TIMEOUT)?;
    capture("home", Home::shows_home)?;
    let inhibitor = logind.inhibitor(TIMEOUT)?;
    contract.read(&notify, &log)?;
    let mut failures = contract.check();
    failures.extend(qml_warnings(&read_log(&log)?));
    drop(shell);
    inhibitor.wait_release(TIMEOUT)?;
    capture("home-retained", Home::shows_home)?;

    // The next one shows nothing before its home.
    let held = engine.hold_manifests(&session.runtime.join("engines-again"))?;
    let log = session.log_path("next-shell");
    let shell = session.start_shell(data, catalog, held.dir(), &log)?;
    wait_until(
        || Ok(logged(&read_log(&session.log_path("compositor"))?, "shell bound") == 2),
        "the next shell",
    )?;
    thread::sleep(FIRST_FRAME);
    capture("home-starting", Home::shows_home)?;
    let mut contract = ServiceContract::default();
    contract.read(&notify, &log)?;
    ensure!(
        contract == ServiceContract::default(),
        "the retained frame counts as home: {contract:?}"
    );
    held.release(TIMEOUT)?;
    wait_until(
        || {
            contract.read(&notify, &log)?;
            Ok(contract.check().is_empty())
        },
        "the next shell's home",
    )?;
    capture("home-next", Home::shows_home)?;

    let inhibitor = logind.inhibitor(TIMEOUT)?;
    ensure!(inhibitor.is_held(), "nothing holds a shutdown back");
    logind.shut_down()?;
    inhibitor.wait_release(TIMEOUT)?;
    ensure!(
        logged(&read_log(&log)?, "boot scene shown") > 0,
        "the shutdown goes on before the boot scene shows"
    );
    capture("shutdown", Home::shows_boot_scene)?;
    failures.extend(qml_warnings(&read_log(&log)?));
    drop(shell);
    capture("shutdown-retained", Home::shows_boot_scene)?;
    Ok(failures)
}
