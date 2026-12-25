//! `org.hearth.Album1` on the session bus (`protocols/dbus/org.hearth.Album1.xml`).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use async_io::Timer;
use hearth_album::{Album, Entry, Error};
use hearth_games::GameId;
use hearth_system::service;
use tracing::{error, info};
use zbus::{Connection, fdo, interface};

use crate::source::Source;

const NAME: &str = "org.hearth.Album1";
const PATH: &str = "/org/hearth/Album1";
/// How long the program answers what the bus had already handed it, once it gave up its name.
const LAST_CALLS: Duration = Duration::from_secs(1);

/// Serves the album on `bus` until no request came for as long as `linger`.
pub async fn serve(
    bus: &Connection,
    album: Album,
    source: Arc<dyn Source>,
    linger: Duration,
) -> zbus::Result<()> {
    let activity = Arc::new(Activity::new());
    let service = AlbumService {
        album,
        source,
        activity: Arc::clone(&activity),
    };
    bus.object_server().at(PATH, service).await?;
    bus.request_name(NAME).await?;
    activity.end(linger).await;
    // The next request starts the program again, once this one has ended.
    service::notify_stopping();
    bus.release_name(NAME).await?;
    activity.end(LAST_CALLS).await;
    Ok(())
}

/// The requests under way, and when the last one ended.
struct Activity(Mutex<(usize, Instant)>);

impl Activity {
    fn new() -> Self {
        Self(Mutex::new((0, Instant::now())))
    }

    fn lock(&self) -> MutexGuard<'_, (usize, Instant)> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts a request until what it returns is dropped.
    fn begin(self: &Arc<Self>) -> Request {
        self.lock().0 += 1;
        Request(Arc::clone(self))
    }

    /// Waits until there has been no request for as long as `quiet`.
    async fn end(&self, quiet: Duration) {
        loop {
            let left = {
                let (requests, last) = *self.lock();
                if requests > 0 {
                    quiet
                } else {
                    quiet.saturating_sub(last.elapsed())
                }
            };
            if left.is_zero() {
                return;
            }
            Timer::after(left).await;
        }
    }
}

struct Request(Arc<Activity>);

impl Drop for Request {
    fn drop(&mut self) {
        let mut activity = self.0.lock();
        activity.0 -= 1;
        activity.1 = Instant::now();
    }
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.hearth.Album1.Error")]
enum Refusal {
    #[zbus(error)]
    Bus(zbus::Error),
    NoGame(String),
    NoRoom(String),
    Failed(String),
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        let message = error.to_string();
        match error {
            Error::NoRoom => Self::NoRoom(message),
            Error::Io(_) => Self::Failed(message),
        }
    }
}

struct AlbumService {
    album: Album,
    source: Arc<dyn Source>,
    activity: Arc<Activity>,
}

#[interface(name = "org.hearth.Album1")]
impl AlbumService {
    #[zbus(out_args("entry_name"))]
    async fn take_picture(&self, game_id: &str, title: String) -> Result<String, Refusal> {
        let _request = self.activity.begin();
        let taken_at = SystemTime::now();
        let game: GameId = game_id.parse().map_err(|_| {
            let message = "game_id is not the id of a game".to_owned();
            Refusal::Bus(fdo::Error::InvalidArgs(message).into())
        })?;
        let (album, source) = (self.album.clone(), Arc::clone(&self.source));
        let taken = blocking::unblock(move || {
            take_picture(&album, source.as_ref(), game, &title, taken_at)
        });
        match taken.await {
            Ok(entry) => {
                info!(%game, %entry, "picture saved");
                Ok(entry.to_string())
            }
            Err(refusal) => {
                error!(%game, error = %refusal, "no picture was saved");
                Err(refusal)
            }
        }
    }
}

fn take_picture(
    album: &Album,
    source: &dyn Source,
    game: GameId,
    title: &str,
    taken_at: SystemTime,
) -> Result<Entry, Refusal> {
    let picture = source
        .picture(&game)
        .map_err(|error| Refusal::Failed(format!("{error:#}")))?
        .ok_or_else(|| Refusal::NoGame("the game shows no picture".to_owned()))?;
    Ok(album.save_picture(game, title, taken_at, &picture)?)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::thread::{self, JoinHandle};

    use async_io::block_on;
    use hearth_album::Picture;
    use hearth_test_inputplumber::SystemBus;
    use zbus::connection::Builder;

    use super::*;

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    const SHOWN: [u8; 32] = [1; 32];
    const BROKEN: [u8; 32] = [2; 32];
    /// Longer than it takes to call the program, and than [`SLOW`].
    const TIMEOUT: Duration = Duration::from_secs(10);
    const SLOW: Duration = Duration::from_millis(300);

    /// Shows the game [`SHOWN`], whose picture takes a while.
    struct Screen;

    impl Source for Screen {
        fn picture(&self, game: &GameId) -> anyhow::Result<Option<Picture>> {
            match *game.as_bytes() {
                SHOWN => {
                    thread::sleep(SLOW);
                    Ok(Picture::new(2, 2, vec![9; 16]))
                }
                BROKEN => Err(anyhow::anyhow!("the driver failed")),
                _ => Ok(None),
            }
        }
    }

    /// Serves the album in `dir`, until no request comes for as long as `linger`.
    fn start(
        bus: &SystemBus,
        dir: &Path,
        linger: Duration,
    ) -> TestResult<JoinHandle<zbus::Result<()>>> {
        let album = Album::open(dir)?;
        let connection = block_on(Builder::address(bus.address()).build())?;
        Ok(thread::spawn(move || {
            block_on(serve(&connection, album, Arc::new(Screen), linger))
        }))
    }

    fn client(bus: &SystemBus) -> TestResult<Connection> {
        let client = block_on(Builder::address(bus.address()).build())?;
        block_on(async {
            let names = fdo::DBusProxy::new(&client).await?;
            let until = Instant::now() + TIMEOUT;
            while !names.name_has_owner(NAME.try_into()?).await? {
                if Instant::now() > until {
                    return Err("the album is not served".into());
                }
                Timer::after(Duration::from_millis(10)).await;
            }
            Ok(client)
        })
    }

    /// Takes a picture of `game`; the name of its entry, or that of the error.
    fn take(client: &Connection, game: &str) -> TestResult<Result<String, String>> {
        let reply = block_on(client.call_method(
            Some(NAME),
            PATH,
            Some(NAME),
            "TakePicture",
            &(game, "Zelda"),
        ));
        match reply {
            Ok(reply) => Ok(Ok(reply.body().deserialize()?)),
            Err(zbus::Error::MethodError(name, _, _)) => Ok(Err(name.to_string())),
            Err(zbus::Error::FDO(error)) => Ok(Err(zbus::DBusError::name(&*error).to_string())),
            Err(error) => Err(error.into()),
        }
    }

    #[test]
    fn a_picture_is_in_the_album_once_the_call_returns() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let place = dir.path().join("album");
        let _program = start(&bus, &place, TIMEOUT)?;
        let client = client(&bus)?;
        let game = GameId::from_digest(SHOWN);
        let name = take(&client, &game.to_string())??;
        let album = Album::open(&place)?;
        let entries = album.entries()?;
        assert_eq!(entries, [name.parse()?]);
        assert_eq!(entries[0].game, game);
        assert_eq!(album.title(&entries[0]).as_deref(), Some("Zelda"));
        assert!(album.thumbnail(&entries[0]).exists());
        Ok(())
    }

    #[test]
    fn what_goes_wrong_has_an_error_of_its_own() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let _program = start(&bus, &dir.path().join("album"), TIMEOUT)?;
        let client = client(&bus)?;
        let id = |digest| GameId::from_digest(digest).to_string();
        for (game, error) in [
            (id([3; 32]), "org.hearth.Album1.Error.NoGame"),
            (id(BROKEN), "org.hearth.Album1.Error.Failed"),
            ("zelda".into(), "org.freedesktop.DBus.Error.InvalidArgs"),
        ] {
            assert_eq!(take(&client, &game)?, Err(error.to_owned()));
        }
        let full = zbus::DBusError::name(&Refusal::from(Error::NoRoom)).to_string();
        assert_eq!(full, "org.hearth.Album1.Error.NoRoom");
        Ok(())
    }

    #[test]
    fn the_program_leaves_once_nothing_was_asked_for_a_while() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let linger = SLOW / 2;
        let program = start(&bus, &dir.path().join("album"), linger)?;
        let client = client(&bus)?;
        let asked = Instant::now();
        // It takes longer than the program lingers.
        take(&client, &GameId::from_digest(SHOWN).to_string())??;
        assert!(!program.is_finished());
        program.join().map_err(|_| "the program failed")??;
        assert!(asked.elapsed() >= SLOW + linger);
        Ok(())
    }

    #[test]
    fn the_interface_is_the_one_of_the_contract() -> TestResult {
        let contract = include_str!("../../../protocols/dbus/org.hearth.Album1.xml");
        let album = Album::open(tempfile::tempdir()?.path())?;
        let service = AlbumService {
            album,
            source: Arc::new(Screen),
            activity: Arc::new(Activity::new()),
        };
        let mut served = String::new();
        zbus::object_server::Interface::introspect_to_writer(&service, &mut served, 0);
        let members = |xml: &str| -> Vec<String> {
            let tags = ["<method", "<arg", "<property", "<signal"];
            xml.lines()
                .map(str::trim)
                .filter(|line| tags.iter().any(|tag| line.starts_with(tag)))
                .map(str::to_owned)
                .collect()
        };
        assert_eq!(members(&served), members(contract));
        Ok(())
    }
}
