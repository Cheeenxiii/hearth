//! A game played through the library, as the engine does.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver as Inbox, Sender};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use hearth_gamestream::Error;
use hearth_gamestream::computer::Computer as Kept;
use hearth_gamestream::host::Host;
use hearth_gamestream::library::Library;
use hearth_gamestream::stream::{
    Codec, Controller, ControllerState, End, Family, Receiver, Settings, Stream, button,
};

use crate::Paired;
use crate::computer::Computer;

const TIMEOUT: Duration = Duration::from_secs(10);
const PICTURES: usize = 30;

enum Event {
    Start(Codec, u16, u16),
    Picture { data: Vec<u8>, whole: bool },
    End(End),
}

struct Console(Sender<Event>);

impl Console {
    fn tell(&self, event: Event) {
        // The test may have seen enough.
        let _ = self.0.send(event);
    }
}

impl Receiver for Console {
    fn start(&self, codec: Codec, width: u16, height: u16) {
        self.tell(Event::Start(codec, width, height));
    }

    fn picture(&self, data: Vec<u8>, whole: bool) -> bool {
        self.tell(Event::Picture { data, whole });
        true
    }

    fn sound(&self, _packet: Option<&[u8]>) {}

    fn vibrate(&self, _controller: u8, _low: u16, _high: u16) {}

    fn quality(&self, _good: bool) {}

    fn end(&self, end: End) {
        self.tell(Event::End(end));
    }
}

fn play(library: &Arc<Library>, host: &Host<'_>, game: u32) -> Result<(Stream, Inbox<Event>)> {
    let settings = Settings {
        width: 1280,
        height: 720,
        rate: 60,
        bit_rate: 10_000,
        codecs: vec![Codec::H264, Codec::Hevc, Codec::Av1],
    };
    let (sender, events) = mpsc::channel();
    let console = Arc::new(Console(sender));
    let stream = Stream::open(Arc::clone(library), host, game, &settings, console)?;
    Ok((stream, events))
}

/// Watches until enough pictures came, the first one whole.
fn watch(events: &Inbox<Event>) -> Result<()> {
    let start = events.recv_timeout(TIMEOUT)?;
    ensure!(
        matches!(start, Event::Start(Codec::H264, 1280, 720)),
        "the software encoder makes H.264"
    );
    for number in 0..PICTURES {
        match events.recv_timeout(TIMEOUT)? {
            Event::Picture { data, whole } => {
                ensure!(data.starts_with(&[0, 0, 0, 1]), "not H.264");
                ensure!(number > 0 || whole, "the first picture is not whole");
            }
            Event::Start(..) => bail!("started twice"),
            Event::End(end) => bail!("ended: {end:?}"),
        }
    }
    Ok(())
}

fn number_of(host: &Host<'_>, title: &str) -> Result<u32> {
    let games = host.games()?;
    let game = games.iter().find(|game| game.title == title);
    Ok(game.context("not listed")?.number)
}

#[test]
fn a_game_is_played_left_found_again_and_ends_by_itself() -> Result<()> {
    let computer = Computer::start("Player", 25_000)?;
    let paired = Paired::new(&computer)?;
    let directory = std::env::var_os("HEARTH_LIBRARIES_DIR").context("HEARTH_LIBRARIES_DIR")?;
    let library = Library::load(&Path::new(&directory).join("libmoonlight-common-c.so"))?;
    let library = Arc::new(library);
    let kept = Kept::load(paired.0.path())?;
    let host = Host::new(&library, &kept)?;
    let tower = number_of(&host, "Tower & Sons")?;

    let (mut stream, events) = play(&library, &host, tower)?;
    stream.connect(0, Controller::new(Family::Xbox, true));
    let state = ControllerState {
        buttons: button::SOUTH,
        ..ControllerState::default()
    };
    stream.send(0, state);
    watch(&events)?;
    drop(stream);
    assert_eq!(host.info()?.open, Some(tower), "leaving closed the game");

    let (stream, events) = play(&library, &host, tower)?;
    watch(&events)?;
    drop(stream);

    let short = number_of(&host, "Short")?;
    let refused = play(&library, &host, short).err();
    let refused = refused.context("two games are open")?;
    let refused = refused.downcast::<Error>()?;
    assert!(matches!(refused, Error::OtherGame(open) if open == tower));
    host.close(tower)?;

    let (_stream, events) = play(&library, &host, short)?;
    watch(&events)?;
    loop {
        match events.recv_timeout(TIMEOUT)? {
            Event::Picture { .. } => {}
            Event::Start(..) => bail!("started twice"),
            Event::End(end) => {
                assert_eq!(end, End::Closed);
                break;
            }
        }
    }
    assert_eq!(host.info()?.open, None);
    Ok(())
}
