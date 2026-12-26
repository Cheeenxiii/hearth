//! The unit of `hearth-sync` under a real systemd user manager.
//!
//! Not part of `cargo test`: it needs a user service manager with unprivileged user
//! namespaces, the units and the program installed as in the image, and to run from
//! `/usr/lib`, which the sandbox shows, with something in `/var/lib/hearth`. CI runs it.
//!
//! Each check logs `check=<name> result=pass|fail[ detail=<text>]`, then the run logs
//! `done passed=<n> failed=<n>`.

mod home;

use std::env;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, UdpSocket};
use std::os::fd::AsFd as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::thread;
use std::time::{Duration, Instant};

use hearth_peer::Item;
use hearth_sync::{Notice, SOCKET_NAME};
use home::memory::TestResult;
use home::{Console, LIMIT, pair};
use rustix::fs::{Mode, fchmod};
use rustix::io::Errno;
use rustix::net::{AddressFamily, SocketType, socket};

const SERVICE: &str = "hearth-sync.service";
const PROGRAM: &str = "/usr/bin/hearth-sync";

fn main() -> ExitCode {
    let mut arguments = env::args_os().skip(1);
    let result = match arguments.next() {
        None => run(),
        Some(probe) if probe == "probe" => {
            probe_sandbox(&arguments.map(PathBuf::from).collect::<Vec<_>>()).map(|()| true)
        }
        Some(_) => Err("usage: systemd".into()),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            println!("failed: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> TestResult<bool> {
    let runtime_dir = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").ok_or("no user session")?);
    let socket = runtime_dir.join(SOCKET_NAME);
    let checks: [(&str, TestResult); 4] = [
        (
            "listens-only-for-the-shell",
            listens_only_for_the_shell(&socket),
        ),
        (
            "starts-again-after-a-crash",
            starts_again_after_a_crash(&socket),
        ),
        (
            "exchanges-saves-and-games",
            exchanges_saves_and_games(&socket),
        ),
        (
            "sees-nothing-of-the-console",
            sees_nothing_of_the_console(&runtime_dir, &socket),
        ),
    ];
    let mut failed = 0;
    for (name, result) in &checks {
        match result {
            Ok(()) => println!("check={name} result=pass"),
            Err(error) => {
                failed += 1;
                println!("check={name} result=fail detail={error}");
            }
        }
    }
    println!("done passed={} failed={failed}", checks.len() - failed);
    Ok(failed == 0)
}

fn listens_only_for_the_shell(socket: &Path) -> TestResult {
    wait_for("the program not to run", || Ok(!is_active()?))?;
    let console = console(socket)?;
    let port = console.port;
    if !is_listening(port)? {
        return Err(format!("nothing listens on port {port}").into());
    }
    drop(console);
    wait_for("the program to end", || Ok(!is_active()?))?;
    if is_listening(port)? {
        return Err(format!("something still listens on port {port}").into());
    }
    let result = property("Result")?;
    if result != "success" {
        return Err(format!("the program ended with {result}").into());
    }
    Ok(())
}

fn starts_again_after_a_crash(socket: &Path) -> TestResult {
    let mut console = console(socket)?;
    // More often than the default limit of starts.
    for _ in 0..7 {
        systemctl(["kill", "--signal=SIGKILL", SERVICE])?;
        console.wait_for("the end", |notice| (*notice == Notice::Ended).then_some(()))?;
        console.wait_started()?;
    }
    Ok(())
}

/// The other console has its program from the same file, without a sandbox.
fn exchanges_saves_and_games(socket: &Path) -> TestResult {
    let one = console(socket)?;
    let other = Console::with_program("Other", PROGRAM.into())?;
    let given = Item::Save(one.store.add_save(b"a save of the one")?);
    let taken = Item::Save(other.store.add_save(b"a save of the other")?);
    let game = other.store.add_game(&[("game.gba", &[42; 1 << 20])])?;
    pair(&one, &other)?;
    other.wait_files(&given)?;
    one.wait_files(&taken)?;
    one.client()?.fetch(game.clone());
    one.wait_files(&Item::Game(game))?;
    Ok(())
}

/// Runs this program in the place of the other, with the same sandbox.
fn sees_nothing_of_the_console(runtime_dir: &Path, socket: &Path) -> TestResult {
    let hidden = [
        PathBuf::from("/var/lib/hearth"),
        env::var_os("HOME").ok_or("no home")?.into(),
        "/etc/passwd".into(),
        "/usr/bin/sh".into(),
        "/usr/share".into(),
        "/proc/self/fd".into(),
        "/proc/1".into(),
        "/sys/fs/cgroup/cgroup.procs".into(),
        "/run/dbus/system_bus_socket".into(),
        "/run/systemd/journal/socket".into(),
        "/run/user".into(),
        runtime_dir.join("bus"),
        runtime_dir.join("systemd"),
    ];
    for path in &hidden {
        if !path.exists() {
            return Err(format!("{} is not here either", path.display()).into());
        }
    }
    let program = env::current_exe()?;
    let mut command = format!("{} probe", program.display());
    for path in &hidden {
        command.push(' ');
        command.push_str(path.to_str().ok_or("a path is not text")?);
    }
    let drop_in = runtime_dir
        .join("systemd/user")
        .join(format!("{SERVICE}.d"));
    fs::create_dir_all(&drop_in)?;
    fs::write(
        drop_in.join("probe.conf"),
        format!("[Service]\nExecStart=\nExecStart={command}\n"),
    )?;
    let report = systemctl(["daemon-reload"]).and_then(|()| {
        wait_for("the program not to run", || Ok(!is_active()?))?;
        let mut link = UnixStream::connect(socket)?;
        link.set_read_timeout(Some(LIMIT))?;
        let mut report = String::new();
        link.read_to_string(&mut report)?;
        Ok(report)
    });
    fs::remove_dir_all(&drop_in)?;
    systemctl(["daemon-reload"])?;
    match report?.as_str() {
        "" => Err("the probe said nothing".into()),
        "sound" => Ok(()),
        faults => Err(faults.replace('\n', "; ").into()),
    }
}

/// Runs in the sandbox: tries what the program must not do, and says on its link what it
/// could.
fn probe_sandbox(hidden: &[PathBuf]) -> TestResult {
    let listener = UnixListener::from(io::stdin().as_fd().try_clone_to_owned()?);
    let (mut link, _) = listener.accept()?;
    let mut faults = Vec::new();
    for entry in fs::read_dir("/")? {
        let name = entry?.file_name();
        if !["usr", "lib", "lib64"].iter().any(|known| name == *known) {
            faults.push(format!("/{} is there", name.display()));
        }
    }
    for path in hidden {
        // An empty directory in its place shows nothing.
        let shows = fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_some())
            || File::open(path).is_ok_and(|file| file.metadata().is_ok_and(|file| file.is_file()));
        if shows {
            faults.push(format!("{} can be read", path.display()));
        }
    }
    for directory in ["/", "/tmp", "/var/tmp", "/dev/shm", "/run", "/usr/lib"] {
        if File::create(Path::new(directory).join("probe")).is_ok() {
            faults.push(format!("{directory} can be written"));
        }
    }
    if socket(AddressFamily::UNIX, SocketType::STREAM, None).is_ok() {
        faults.push("a local socket can be made".to_owned());
    }
    if socket(AddressFamily::NETLINK, SocketType::RAW, None).is_err() {
        faults.push("the addresses cannot be listed".to_owned());
    }
    for address in [IpAddr::from(Ipv4Addr::UNSPECIFIED), any_address()] {
        if let Err(error) = UdpSocket::bind((address, 0)) {
            faults.push(format!("the network cannot be used: {error}"));
        }
    }
    if fchmod(&link, Mode::RUSR) != Err(Errno::PERM) {
        faults.push("the rights of a file can be changed".to_owned());
    }
    let report = if faults.is_empty() {
        "sound".to_owned()
    } else {
        faults.join("\n")
    };
    link.write_all(report.as_bytes())?;
    Ok(())
}

/// Every address of the machine, whose kernel may be without IPv6.
fn any_address() -> IpAddr {
    match UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)) {
        Ok(_) => Ipv6Addr::UNSPECIFIED.into(),
        Err(_) => Ipv4Addr::UNSPECIFIED.into(),
    }
}

/// A console whose program is the unit.
fn console(socket: &Path) -> TestResult<Console> {
    let address = (any_address(), 0).into();
    let mut console = Console::at("Console", socket.to_owned(), address, true)?;
    console.wait_started()?;
    Ok(console)
}

/// Whether a socket of this network is bound to `port` over UDP.
fn is_listening(port: u16) -> TestResult<bool> {
    let suffix = format!(":{port:04X}");
    let mut sockets = fs::read_to_string("/proc/net/udp")?;
    // Missing without IPv6.
    sockets += &fs::read_to_string("/proc/net/udp6").unwrap_or_default();
    Ok(sockets
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1))
        .any(|local| local.ends_with(&suffix)))
}

fn is_active() -> TestResult<bool> {
    Ok(!matches!(
        property("ActiveState")?.as_str(),
        "inactive" | "failed"
    ))
}

fn property(name: &str) -> TestResult<String> {
    let output = Command::new("systemctl")
        .args(["--user", "show", "--value", "--property", name, SERVICE])
        .output()?;
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn systemctl<const N: usize>(arguments: [impl AsRef<OsStr>; N]) -> TestResult {
    let status = Command::new("systemctl")
        .arg("--user")
        .args(arguments)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("systemctl failed: {status}").into())
    }
}

fn wait_for(what: &str, mut is_so: impl FnMut() -> TestResult<bool>) -> TestResult {
    let begin = Instant::now();
    while !is_so()? {
        if begin.elapsed() > LIMIT {
            return Err(format!("waited in vain for {what}").into());
        }
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}
