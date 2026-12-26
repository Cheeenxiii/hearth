//! Both ends of the link, with a program that has no network, and programs that no longer do
//! what they were made for.

#[path = "../tests/home/memory.rs"]
#[allow(dead_code, reason = "each test program uses a part of it")]
mod memory;

use std::io::{Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use hearth_peer::{
    Answer, CoverSize, DeviceKind, Event, GameKey, Introduction, Item, NodeSettings, Offer, Part,
    PublicKey, Reception, Request, RequestError, SecretKey, Services as _, Store, StoreError,
};
use hearth_save::Digest;
use tempfile::TempDir;

use crate::frame::{End, Frame, FrameError, Kind};
use crate::link::{CALLS_AT_ONCE, Outbox};
use crate::message::{Answered, Asked, Call, Command, Reply, Start, Started};
use crate::program::store::Remote;
use crate::{Client, Notice, SOCKET_NAME};
use memory::{Echo, Memory, TestResult};

const PORT: u16 = 4327;

/// The end of the shell, and the socket on which programs answer it.
struct Shell {
    client: Client,
    notices: Receiver<Notice>,
    listener: UnixListener,
    _runtime_dir: TempDir,
}

fn settings() -> TestResult<NodeSettings> {
    let transport = SecretKey::generate()?;
    let introduction = Introduction::new(
        &SecretKey::generate()?,
        &transport.public(),
        DeviceKind::Console,
        "Console",
    );
    Ok(NodeSettings {
        transport,
        introduction,
        address: ([127, 0, 0, 1], 0).into(),
        is_announced: false,
    })
}

impl Shell {
    fn new(store: Arc<dyn Store>) -> TestResult<Self> {
        let runtime_dir = TempDir::new()?;
        let socket = runtime_dir.path().join(SOCKET_NAME);
        let listener = UnixListener::bind(&socket)?;
        let (client, notices) = Client::start(socket, &settings()?, store, Arc::new(Echo))?;
        Ok(Self {
            client,
            notices,
            listener,
            _runtime_dir: runtime_dir,
        })
    }

    /// The link of a program that has just started.
    fn program(&self) -> TestResult<UnixStream> {
        let (link, _) = self.listener.accept()?;
        let start = Frame::read(&link, End::Program)?;
        assert_eq!(start.kind, Kind::Start);
        start.said::<Start>()?.settings()?;
        Frame::new(Kind::Started, 0, &Started::Port(PORT))?.write(&link)?;
        assert_eq!(
            self.notices.recv_blocking()?,
            Notice::Started { port: PORT }
        );
        Ok(link)
    }
}

/// A program that only passes on replies, with the link on which it does.
fn remote(link: &UnixStream) -> TestResult<Arc<Remote>> {
    let remote = Arc::new(Remote::new(Outbox::open(link.try_clone()?)?));
    let (link, answered) = (link.try_clone()?, Arc::clone(&remote));
    thread::spawn(move || {
        while let Ok(frame) = Frame::read(&link, End::Program) {
            if answered.answered(frame).is_err() {
                break;
            }
        }
        answered.end();
    });
    Ok(remote)
}

fn memory() -> TestResult<Memory> {
    Memory::new(SecretKey::generate()?.public())
}

fn device() -> TestResult<PublicKey> {
    Ok(SecretKey::generate()?.public())
}

/// The first digest that an offer lacks.
fn missing(reception: Reception) -> TestResult<Digest> {
    let Reception::Missing(files) = reception else {
        return Err("the offer is not taken".into());
    };
    Ok(files.first().ok_or("nothing is missing")?.digest)
}

#[test]
fn every_call_reaches_the_store_of_the_shell() -> TestResult {
    let store = Arc::new(memory()?);
    let save = store.add_save(b"a save")?;
    let game = store.add_game(&[("game.gba", b"a game")])?;
    let shell = Shell::new(store.clone())?;
    let link = shell.program()?;
    let remote = remote(&link)?;
    let device = device()?;

    assert_eq!(remote.overview()?, store.overview()?);
    remote.learn_devices(remote.devices()?)?;
    remote.learn_players(remote.players()?)?;
    remote.learn_marks(remote.marks()?)?;
    remote.learn_layouts(remote.layouts()?)?;
    remote.learn_wanted(vec![hearth_peer::Wanted {
        key: game.clone(),
        by: device,
    }])?;
    assert_eq!(remote.wanted()?, store.wanted()?);
    assert_eq!(remote.saves()?, store.saves()?);
    assert_eq!(remote.lacking(remote.saves()?)?, []);
    assert_eq!(remote.earlier_saves(&save)?, []);
    assert_eq!(remote.games(&device)?, None);
    remote.learn_games(&device, hearth_peer::GameList::default())?;
    assert!(remote.games(&device)?.is_some());
    assert_eq!(remote.lacking_covers(&device)?, []);
    assert_eq!(remote.cover(&game, CoverSize::Small)?, None);
    let image = vec![7; 2 << 20];
    remote.learn_cover(&game, CoverSize::Full, image.clone())?;
    assert_eq!(remote.cover(&game, CoverSize::Full)?, Some(image));
    let item = Item::Save(save);
    assert_eq!(remote.offer(&item)?, store.offer(&item)?);
    assert!(remote.take_game(&device, &game)?);
    assert!(remote.keeps_game(&game)?);
    assert!(!remote.remove_game(&game)?);
    assert_eq!(
        remote.answer(&device, "echo", "hello"),
        Some("hello".to_owned())
    );
    assert_eq!(remote.answer(&device, "other", "hello"), None);
    Ok(())
}

#[test]
fn a_game_goes_through_descriptors_alone() -> TestResult {
    let giver = memory()?;
    let content = vec![42; 5 << 20];
    let game = Item::Game(giver.add_game(&[("game.gba", &content)])?);
    let offer = giver.offer(&game)?.ok_or("no offer")?;

    let store = Arc::new(memory()?);
    let shell = Shell::new(store.clone())?;
    let link = shell.program()?;
    let remote = remote(&link)?;

    let digest = missing(remote.receive(&device()?, offer)?)?;
    let mut sink = remote.sink(&game, &digest)?;
    sink.write_all(&content[..100])?;
    drop(sink);
    // Taken up again where it stopped.
    let mut sink = remote.sink(&game, &digest)?;
    sink.write_all(&content[100..])?;
    let copy = sink.try_clone()?;
    drop(sink);
    assert!(
        remote.received(&game, &digest).is_err(),
        "a file that is still open for writing is not checked"
    );
    drop(copy);
    remote.received(&game, &digest)?;
    assert!(remote.sink(&game, &digest).is_err(), "it was checked");
    remote.commit(&game)?;
    assert_eq!(store.files(&game)?, Some([content.clone()].into()));

    let mut source = remote.source(&game, &digest)?;
    let mut read = Vec::new();
    source.read_to_end(&mut read)?;
    assert_eq!(read, content);
    assert!(source.write_all(b"other").is_err());
    Ok(())
}

#[test]
fn the_failures_of_the_store_keep_their_meaning() -> TestResult {
    let giver = memory()?;
    let game = Item::Game(giver.add_game(&[("game.gba", b"a game")])?);
    let offer = giver.offer(&game)?.ok_or("no offer")?;
    let shell = Shell::new(Arc::new(memory()?))?;
    let link = shell.program()?;
    let remote = remote(&link)?;

    assert!(matches!(
        remote.source(&game, &Digest::of(b"none")),
        Err(StoreError::Gone)
    ));
    let digest = missing(remote.receive(&device()?, offer)?)?;
    assert!(matches!(
        remote.received(&game, &digest),
        Err(StoreError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound
    ));
    remote.sink(&game, &digest)?.write_all(b"another")?;
    assert!(matches!(
        remote.received(&game, &digest),
        Err(StoreError::Damaged)
    ));
    Ok(())
}

/// A store in which `game` waits to be put in place, by a commit that runs `during`.
fn waiting(during: impl Fn() + Send + Sync + 'static) -> TestResult<(Arc<Memory>, Item)> {
    let giver = memory()?;
    let game = Item::Game(giver.add_game(&[("game.gba", b"a game")])?);
    let offer = giver.offer(&game)?.ok_or("no offer")?;
    let mut store = memory()?;
    store.during_commit = Box::new(during);
    let digest = missing(store.receive(&device()?, offer)?)?;
    store.sink(&game, &digest)?.write_all(b"a game")?;
    store.received(&game, &digest)?;
    Ok((Arc::new(store), game))
}

#[test]
fn calls_are_answered_while_another_one_lasts() -> TestResult {
    let barrier = Arc::new(Barrier::new(2));
    let (store, game) = waiting({
        let barrier = Arc::clone(&barrier);
        move || {
            barrier.wait();
            barrier.wait();
        }
    })?;
    let shell = Shell::new(store)?;
    let link = shell.program()?;
    let remote = remote(&link)?;
    let commit = thread::spawn({
        let (remote, game) = (Arc::clone(&remote), game.clone());
        move || remote.commit(&game)
    });
    barrier.wait();
    let others: Vec<_> = (0..4 * CALLS_AT_ONCE)
        .map(|_| {
            let remote = Arc::clone(&remote);
            thread::spawn(move || remote.overview())
        })
        .collect();
    for other in others {
        other.join().map_err(|_| "a call failed")??;
    }
    assert!(!commit.is_finished());
    barrier.wait();
    commit.join().map_err(|_| "the commit failed")??;
    Ok(())
}

#[test]
fn a_program_killed_during_a_call_leaves_the_shell_standing() -> TestResult {
    let barrier = Arc::new(Barrier::new(2));
    let (store, game) = waiting({
        let barrier = Arc::clone(&barrier);
        move || {
            barrier.wait();
            barrier.wait();
        }
    })?;
    let shell = Shell::new(store.clone())?;
    let link = shell.program()?;
    Frame::new(Kind::Call, 1, &Call::Commit(game.clone()))?.write(&link)?;
    barrier.wait();
    drop(link);
    assert_eq!(shell.notices.recv_blocking()?, Notice::Ended);
    // The next program is there before the call of the one before is over.
    let link = shell.program()?;
    let remote = remote(&link)?;
    remote.overview()?;
    barrier.wait();
    let Item::Game(game) = game else {
        return Err("not a game".into());
    };
    let begin = Instant::now();
    while !remote.keeps_game(&game)? {
        assert!(
            begin.elapsed() < Duration::from_secs(10),
            "the game is lost"
        );
    }
    Ok(())
}

#[test]
fn a_program_without_its_shell_waits_for_nothing() -> TestResult {
    let barrier = Arc::new(Barrier::new(2));
    let (store, game) = waiting({
        let barrier = Arc::clone(&barrier);
        move || {
            barrier.wait();
            barrier.wait();
        }
    })?;
    let shell = Shell::new(store)?;
    let link = shell.program()?;
    let remote = remote(&link)?;
    let commit = thread::spawn({
        let remote = Arc::clone(&remote);
        move || remote.commit(&game)
    });
    barrier.wait();
    drop(shell);
    assert!(commit.join().map_err(|_| "the commit failed")?.is_err());
    assert!(remote.overview().is_err());
    barrier.wait();
    Ok(())
}

/// The node reads the devices of the home before it opens the network.
#[test]
fn a_program_reads_the_store_before_it_has_started() -> TestResult {
    let shell = Shell::new(Arc::new(memory()?))?;
    let (link, _) = shell.listener.accept()?;
    Frame::read(&link, End::Program)?;
    let remote = remote(&link)?;
    remote.devices()?;
    assert!(shell.notices.is_empty());
    Frame::new(Kind::Started, 0, &Started::Port(PORT))?.write(&link)?;
    assert_eq!(
        shell.notices.recv_blocking()?,
        Notice::Started { port: PORT }
    );
    Ok(())
}

/// A program that has started, then does `what`. Says whether the shell left it.
fn is_left(what: impl FnOnce(&UnixStream) -> TestResult) -> TestResult<bool> {
    let shell = Shell::new(Arc::new(memory()?))?;
    let link = shell.program()?;
    what(&link)?;
    link.set_read_timeout(Some(Duration::from_secs(1)))?;
    let is_left = loop {
        match Frame::read(&link, End::Program) {
            Ok(_) => {}
            Err(FrameError::Ended) => break true,
            // The shell left without reading all that it was sent.
            Err(FrameError::Io(error)) if error.kind() == std::io::ErrorKind::ConnectionReset => {
                break true;
            }
            Err(_) => break false,
        }
    };
    if is_left {
        // Any other notice came before.
        while shell.notices.recv_blocking()? != Notice::Ended {}
        drop(link);
        remote(&shell.program()?)?.overview()?;
    }
    Ok(is_left)
}

#[test]
fn a_hostile_program_is_left() -> TestResult {
    type What = Box<dyn FnOnce(&UnixStream) -> TestResult>;
    let with = SecretKey::generate()?;
    let transport = SecretKey::generate()?.public();
    let paired = Event::Paired {
        with: Introduction::new(&with, &transport, DeviceKind::Console, "Other"),
        transport,
        address: ([127, 0, 0, 1], 1).into(),
    };
    let write = |bytes: Vec<u8>| -> What { Box::new(move |mut link| Ok(link.write_all(&bytes)?)) };
    let say = |frame: Frame| -> What { Box::new(move |link| Ok(frame.write(link)?)) };
    let mut endless = vec![Kind::Call as u8];
    endless.extend([0xff; 16]);
    let cases: Vec<(&str, What)> = vec![
        ("garbage", write(b"GET / HTTP/1.1\r\n\r\n".to_vec())),
        ("a size without end", write(endless)),
        (
            "an answer to nothing",
            say(Frame::new(
                Kind::Answer,
                5,
                &Answered::Answer(Box::new(Answer::Yes)),
            )?),
        ),
        (
            "a second start",
            say(Frame::new(Kind::Started, 0, &Started::Port(1))?),
        ),
        (
            "an unknown event",
            say(Frame::new(Kind::Event, 0, &"reboot")?),
        ),
        (
            "a device that nobody confirmed",
            say(Frame::new(Kind::Event, 0, &paired)?),
        ),
        (
            "a descriptor",
            say(Frame::new(Kind::Call, 1, &Call::Overview)?
                .with_file(Some(OwnedFd::from(tempfile::tempfile()?)))),
        ),
    ];
    for (name, what) in cases {
        assert!(is_left(what)?, "{name}");
    }
    Ok(())
}

#[test]
fn a_program_that_asks_too_much_at_once_is_left() -> TestResult {
    let (store, game) = waiting(|| thread::sleep(Duration::from_secs(2)))?;
    let shell = Shell::new(store)?;
    let link = shell.program()?;
    for id in 0..=u64::try_from(CALLS_AT_ONCE)? {
        // Those that find the item gone are over at once.
        let call = Call::Commit(game.clone());
        Frame::new(Kind::Call, id, &call)?.write(&link)?;
    }
    assert_eq!(shell.notices.recv_blocking()?, Notice::Ended);
    Ok(())
}

#[test]
fn a_call_that_cannot_be_read_fails_alone() -> TestResult {
    assert!(!is_left(|link| {
        Frame::new(Kind::Call, 9, &"format-the-disk")?.write(link)?;
        let reply = Frame::read(link, End::Program)?;
        assert_eq!(reply.id, 9);
        assert!(matches!(reply.said()?, Reply::Failed(_)));
        Ok(())
    })?);
    Ok(())
}

#[test]
fn commands_events_and_requests_cross_the_link() -> TestResult {
    let shell = Shell::new(Arc::new(memory()?))?;
    let device = device()?;
    let request = |request| async_io::block_on(shell.client.request(&device, request));
    assert!(matches!(
        request(Request::Overview),
        Err(RequestError::Offline)
    ));
    let link = shell.program()?;

    let game = GameKey {
        game: memory::game()?,
        version: Digest::of(b"version"),
    };
    shell.client.fetch(game.clone());
    shell.client.hold_games(true);
    for command in [Command::Fetch(game.clone()), Command::HoldGames(true)] {
        let frame = Frame::read(&link, End::Program)?;
        assert_eq!(frame.kind, Kind::Command);
        assert_eq!(frame.said::<Command>()?, command);
    }

    let event = Event::Learnt(Part::Saves);
    Frame::new(Kind::Event, 0, &event)?.write(&link)?;
    assert_eq!(shell.notices.recv_blocking()?, Notice::Event(event));

    let program = thread::spawn(move || -> Result<Asked, FrameError> {
        let frame = Frame::read(&link, End::Program)?;
        let asked = frame.said()?;
        Frame::new(
            Kind::Answer,
            frame.id,
            &Answered::Answer(Box::new(Answer::Yes)),
        )?
        .write(&link)?;
        // The next one is never answered.
        Frame::read(&link, End::Program)?;
        Ok(asked)
    });
    assert_eq!(request(Request::KeepsGame(game.clone()))?, Answer::Yes);
    assert!(matches!(
        request(Request::Overview),
        Err(RequestError::Lost)
    ));
    let asked = program.join().map_err(|_| "the program failed")??;
    assert_eq!(asked.device, device);
    assert_eq!(asked.request, Request::KeepsGame(game));
    Ok(())
}

/// What another device sent is as deep as JSON may be, and one level deeper here.
#[test]
fn an_offer_that_is_too_deep_does_not_end_the_link() -> TestResult {
    let giver = memory()?;
    let game = giver.add_game(&[("game.gba", b"a game")])?;
    let Some(Offer::Game(mut offer)) = giver.offer(&Item::Game(game))? else {
        return Err("no offer".into());
    };
    let mut deep = serde_json::Value::Null;
    for _ in 0..200 {
        deep = serde_json::Value::Array(vec![deep]);
    }
    offer.record.insert("deep".to_owned(), deep);
    let shell = Shell::new(Arc::new(memory()?))?;
    let link = shell.program()?;
    let remote = remote(&link)?;
    assert!(remote.receive(&device()?, Offer::Game(offer)).is_err());
    remote.overview()?;
    Ok(())
}

#[test]
fn a_client_that_is_dropped_ends_the_program() -> TestResult {
    let shell = Shell::new(Arc::new(memory()?))?;
    let link = shell.program()?;
    drop(shell.client);
    assert!(matches!(
        Frame::read(&link, End::Program),
        Err(FrameError::Ended)
    ));
    shell.listener.set_nonblocking(true)?;
    thread::sleep(Duration::from_secs(1));
    assert!(shell.listener.accept().is_err(), "nobody connects again");
    Ok(())
}
