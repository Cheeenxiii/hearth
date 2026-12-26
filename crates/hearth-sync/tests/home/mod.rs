//! Consoles for the tests of the whole program: a shell, whose store is in memory, and the
//! program that it reaches through its socket.

#![allow(dead_code, reason = "each test program uses a part of it")]

pub mod memory;

use std::net::SocketAddr;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use hearth_peer::{
    Device, DeviceKind, Digits, Event, Introduction, Item, NodeSettings, PublicKey, SecretKey,
};
use hearth_sync::{Client, Notice, SOCKET_NAME};
use memory::{Echo, Memory, TestResult};
use tempfile::TempDir;

/// How long anything may take. Nothing waits for it to pass unless a test fails.
pub const LIMIT: Duration = Duration::from_secs(30);

pub struct Console {
    pub key: SecretKey,
    pub name: &'static str,
    pub store: Arc<Memory>,
    pub client: Option<Client>,
    pub notices: Receiver<Notice>,
    pub port: u16,
    /// The program of its own; `None` for one that the service manager runs.
    pub program: Option<Program>,
}

/// A program that this process starts, as the service manager does.
pub struct Program {
    path: PathBuf,
    listener: UnixListener,
    child: Child,
    runtime_dir: TempDir,
}

impl Program {
    fn start(path: PathBuf) -> TestResult<Self> {
        let runtime_dir = TempDir::new()?;
        let listener = UnixListener::bind(runtime_dir.path().join(SOCKET_NAME))?;
        Ok(Self {
            child: spawn(&path, &listener)?,
            path,
            listener,
            runtime_dir,
        })
    }

    pub fn is_over(&mut self) -> TestResult<bool> {
        Ok(self.child.try_wait()?.is_some())
    }

    pub fn kill(&mut self) -> TestResult {
        self.child.kill()?;
        self.child.wait()?;
        Ok(())
    }

    pub fn start_again(&mut self) -> TestResult {
        self.child = spawn(&self.path, &self.listener)?;
        Ok(())
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        // Fails for a program that already ended.
        let _ = self.kill();
    }
}

fn spawn(path: &PathBuf, listener: &UnixListener) -> TestResult<Child> {
    Ok(Command::new(path)
        .stdin(Stdio::from(OwnedFd::from(listener.try_clone()?)))
        .spawn()?)
}

impl Console {
    /// One whose program is the file at `path`.
    pub fn with_program(name: &'static str, path: PathBuf) -> TestResult<Self> {
        let program = Program::start(path)?;
        let socket = program.runtime_dir.path().join(SOCKET_NAME);
        let mut console = Self::at(name, socket, ([127, 0, 0, 1], 0).into(), false)?;
        console.program = Some(program);
        console.wait_started()?;
        Ok(console)
    }

    /// One whose program starts when something connects to `socket`.
    pub fn at(
        name: &'static str,
        socket: PathBuf,
        address: SocketAddr,
        is_announced: bool,
    ) -> TestResult<Self> {
        let key = SecretKey::generate()?;
        let transport = SecretKey::generate()?;
        let settings = NodeSettings {
            introduction: Introduction::new(&key, &transport.public(), DeviceKind::Console, name),
            transport,
            address,
            is_announced,
        };
        let store = Arc::new(Memory::new(key.public())?);
        let (client, notices) = Client::start(socket, &settings, store.clone(), Arc::new(Echo))?;
        Ok(Self {
            key,
            name,
            store,
            client: Some(client),
            notices,
            port: 0,
            program: None,
        })
    }

    pub fn id(&self) -> PublicKey {
        self.key.public()
    }

    pub fn address(&self) -> SocketAddr {
        ([127, 0, 0, 1], self.port).into()
    }

    pub fn client(&self) -> TestResult<&Client> {
        Ok(self.client.as_ref().ok_or("the shell is gone")?)
    }

    /// What `pick` takes of the first notice that it takes; those before are dropped.
    pub fn wait_for<T>(&self, what: &str, pick: impl Fn(&Notice) -> Option<T>) -> TestResult<T> {
        let begin = Instant::now();
        while begin.elapsed() < LIMIT {
            match self.notices.try_recv() {
                Ok(notice) => {
                    if let Some(picked) = pick(&notice) {
                        return Ok(picked);
                    }
                }
                Err(_) => thread::sleep(Duration::from_millis(5)),
            }
        }
        Err(format!("{}: {what} never came", self.name).into())
    }

    pub fn wait_started(&mut self) -> TestResult {
        self.port = self.wait_for("the start", |notice| match notice {
            Notice::Started { port } => Some(*port),
            _ => None,
        })?;
        Ok(())
    }

    pub fn wait_digits(&self) -> TestResult<Digits> {
        self.wait_for("the digits", |notice| match notice {
            Notice::Event(Event::Compare { digits, .. }) => Some(*digits),
            _ => None,
        })
    }

    /// Signs the entry of the device that both players confirmed.
    pub fn sign_paired(&self) -> TestResult<PublicKey> {
        let device = self.wait_for("the end of the pairing", |notice| match notice {
            Notice::Event(Event::Paired {
                with, transport, ..
            }) => Some(Device {
                key: with.key,
                transport: *transport,
                kind: DeviceKind::Console,
                name: with.name.clone(),
                version: 1,
            }),
            _ => None,
        })?;
        self.store.add_device(&self.key, &device)?;
        self.client()?.devices_changed();
        Ok(device.key)
    }

    pub fn wait_online(&self, other: &PublicKey) -> TestResult {
        self.wait_for("the other console", |notice| {
            let is_other = matches!(
                notice,
                Notice::Event(Event::Online { device, .. }) if device == other
            );
            is_other.then_some(())
        })
    }

    /// The files of an item, once it is here.
    pub fn wait_files(&self, item: &Item) -> TestResult<Vec<Vec<u8>>> {
        let begin = Instant::now();
        while begin.elapsed() < LIMIT {
            if let Some(files) = self.store.files(item)? {
                return Ok(files.into_iter().collect());
            }
            thread::sleep(Duration::from_millis(5));
        }
        Err(format!("{}: {item:?} never came", self.name).into())
    }
}

/// Has both players add the other console.
pub fn pair(one: &Console, other: &Console) -> TestResult {
    one.client()?.open_pairing();
    other.client()?.open_pairing();
    // The commands of one link keep their order, those of two do not.
    let begin = Instant::now();
    let digits = loop {
        one.client()?.pair_at(other.address());
        let answer = one.wait_for("an answer to the pairing", |notice| match notice {
            Notice::Event(Event::Compare { digits, .. }) => Some(Some(*digits)),
            Notice::Event(Event::PairingFailed(_)) => Some(None),
            _ => None,
        })?;
        if let Some(digits) = answer {
            break digits;
        }
        if begin.elapsed() > LIMIT {
            return Err("the other console adds no device".into());
        }
    };
    assert_eq!(digits, other.wait_digits()?);
    one.client()?.answer_pairing(true);
    other.client()?.answer_pairing(true);
    assert_eq!(one.sign_paired()?, other.id());
    assert_eq!(other.sign_paired()?, one.id());
    one.client()?.close_pairing();
    other.client()?.close_pairing();
    one.wait_online(&other.id())?;
    other.wait_online(&one.id())
}
