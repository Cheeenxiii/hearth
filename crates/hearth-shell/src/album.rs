//! The album: asks `hearth-album` for pictures of the game in front, reads what the album holds
//! and deletes from it, off the UI thread (`docs/adr/0086-pictures-and-clips-of-games.md`).

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use async_channel::Receiver;
use futures_util::StreamExt;
use hearth_album::{Album, Entry};
use hearth_games::GameId;
use hearth_system::bus::{CALL_TIMEOUT, within};
use tracing::{error, info};
use zbus::Connection;
use zbus::connection::Builder;

const NAME: &str = "org.hearth.Album1";
const PATH: &str = "/org/hearth/Album1";
const NO_ROOM: &str = "org.hearth.Album1.Error.NoRoom";
/// A picture is on the storage when the program answers: a slow memory card takes a while.
const TAKE_TIMEOUT: Duration = Duration::from_secs(20);

/// A picture to take of the game in front.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Shot {
    pub game: GameId,
    pub title: String,
}

/// What the state asks about the files, done one at a time, in order.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Command {
    /// [`Report::Read`] answers it.
    Read,
    /// [`Report::Deleted`] answers it, then [`Report::Read`].
    Delete(Vec<Entry>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// Whether the picture asked for was saved.
    Taken(Result<(), TakeError>),
    /// None when the album could not be read.
    Read(Option<Contents>),
    Deleted {
        entries: Vec<Entry>,
        /// Whether none of them is left.
        whole: bool,
    },
}

/// Why a picture was not saved. The journal says more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TakeError {
    /// The storage has no room left for it.
    NoRoom,
    Failed,
}

/// What the album holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Contents {
    /// The newest first.
    pub entries: Vec<Entry>,
    /// The title of each game, as its files have it.
    pub titles: BTreeMap<GameId, String>,
    /// Bytes on the storage.
    pub size: u64,
}

/// Takes the pictures asked for. Each one is taken as it is asked, whether the one before is
/// saved or not.
pub async fn take(shots: Receiver<Shot>, report: impl Fn(Report)) {
    let session = async || {
        Builder::session()
            .method_timeout(TAKE_TIMEOUT)
            .build()
            .await
    };
    take_through(session, shots, report).await;
}

async fn take_through(
    connect: impl AsyncFn() -> zbus::Result<Connection>,
    shots: Receiver<Shot>,
    report: impl Fn(Report),
) {
    let (connect, report) = (&connect, &report);
    shots
        .for_each_concurrent(None, |shot| async move {
            let taken = match within(CALL_TIMEOUT, connect()).await {
                Ok(bus) => ask(&bus, &shot).await,
                Err(error) => Err(error),
            };
            report(Report::Taken(taken.map_err(|error| {
                error!(game = %shot.game, %error, "no picture was saved");
                match &error {
                    zbus::Error::MethodError(name, ..) if name.as_str() == NO_ROOM => {
                        TakeError::NoRoom
                    }
                    _ => TakeError::Failed,
                }
            })));
        })
        .await;
}

/// Returns once the picture is on the storage. The bus starts the program if need be.
async fn ask(bus: &Connection, shot: &Shot) -> zbus::Result<()> {
    let asked = (shot.game.to_string(), &shot.title);
    let reply = bus
        .call_method(Some(NAME), PATH, Some(NAME), "TakePicture", &asked)
        .await?;
    let entry: String = reply.body().deserialize()?;
    info!(entry, "picture saved");
    Ok(())
}

/// Runs the `commands` on the album in `dir`.
pub async fn serve(dir: PathBuf, commands: Receiver<Command>, report: impl Fn(Report)) {
    let album = Album::at(&dir);
    while let Ok(command) = commands.recv().await {
        if let Command::Delete(entries) = command {
            let (from, gone) = (album.clone(), entries.clone());
            let deleted = blocking::unblock(move || from.delete(&gone)).await;
            if let Err(error) = &deleted {
                error!(%error, "cannot delete from the album");
            }
            report(Report::Deleted {
                entries,
                whole: deleted.is_ok(),
            });
        }
        let from = album.clone();
        let contents = blocking::unblock(move || read(&from)).await;
        report(Report::Read(
            contents
                .inspect_err(|error| error!(%error, "cannot read the album"))
                .ok(),
        ));
    }
}

fn read(album: &Album) -> io::Result<Contents> {
    let entries = album.entries()?;
    let mut titles = BTreeMap::new();
    for entry in &entries {
        if !titles.contains_key(&entry.game)
            && let Some(title) = album.title(entry)
        {
            titles.insert(entry.game, title);
        }
    }
    Ok(Contents {
        entries,
        titles,
        size: album.size()?,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;
    use std::time::SystemTime;

    use async_io::block_on;
    use hearth_album::Picture;
    use hearth_test_inputplumber::SystemBus;
    use zbus::interface;

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const TIMEOUT: Duration = Duration::from_secs(10);

    #[derive(Debug, zbus::DBusError)]
    #[zbus(prefix = "org.hearth.Album1.Error")]
    enum Refusal {
        #[zbus(error)]
        Bus(zbus::Error),
        NoGame(String),
        NoRoom(String),
    }

    /// Answers as the program does, by the title asked for.
    struct Program;

    #[interface(name = "org.hearth.Album1")]
    impl Program {
        async fn take_picture(&self, game_id: &str, title: &str) -> Result<String, Refusal> {
            match title {
                "Full" => Err(Refusal::NoRoom("full".into())),
                "Gone" => Err(Refusal::NoGame("gone".into())),
                _ => Ok(format!("20261225T224019Z-{game_id}.png")),
            }
        }
    }

    fn game(byte: u8) -> GameId {
        GameId::from_digest([byte; 32])
    }

    #[test]
    fn a_picture_is_asked_of_the_program_and_its_errors_are_told_apart() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let address = bus.address().to_owned();
        let (shots, asked) = async_channel::unbounded();
        let (reports, reported) = mpsc::channel();
        let through = address.clone();
        let client = thread::spawn(move || {
            block_on(take_through(
                async || Builder::address(through.as_str()).build().await,
                asked,
                |report| {
                    let _ = reports.send(report);
                },
            ));
        });
        let shoot = |title: &str| {
            shots.try_send(Shot {
                game: game(1),
                title: title.into(),
            })
        };
        shoot("Before the program")?;
        let failed = Report::Taken(Err(TakeError::Failed));
        assert_eq!(reported.recv_timeout(TIMEOUT)?, failed);

        let _served = block_on(
            Builder::address(address.as_str())
                .serve_at(PATH, Program)
                .name(NAME)
                .build(),
        )?;
        for (title, report) in [
            ("Zelda", Report::Taken(Ok(()))),
            ("Full", Report::Taken(Err(TakeError::NoRoom))),
            ("Gone", failed),
        ] {
            shoot(title)?;
            assert_eq!(reported.recv_timeout(TIMEOUT)?, report, "{title}");
        }
        drop(shots);
        client.join().map_err(|_| "the client failed")?;
        Ok(())
    }

    #[test]
    fn the_album_is_read_and_deleted_from() -> TestResult {
        let dir = tempfile::tempdir()?;
        let place = dir.path().join("album");
        let (commands, asked) = async_channel::unbounded();
        let (reports, reported) = mpsc::channel();
        let served = place.clone();
        thread::spawn(move || {
            block_on(serve(served, asked, move |report| {
                let _ = reports.send(report);
            }));
        });
        commands.try_send(Command::Read)?;
        let empty = Report::Read(Some(Contents::default()));
        assert_eq!(reported.recv_timeout(TIMEOUT)?, empty);

        let album = Album::open(&place)?;
        let picture = || Picture::new(2, 2, vec![9; 16]).ok_or("no picture");
        let taken = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let old = album.save_picture(game(1), "Zelda", taken, &picture()?)?;
        let later = taken + Duration::from_secs(60);
        let new = album.save_picture(game(1), "", later, &picture()?)?;
        commands.try_send(Command::Read)?;
        let Report::Read(Some(contents)) = reported.recv_timeout(TIMEOUT)? else {
            return Err("the album was not read".into());
        };
        assert_eq!(contents.entries, [new, old]);
        assert_eq!(
            contents.titles,
            BTreeMap::from([(game(1), "Zelda".to_owned())]),
            "the newest file has no title"
        );
        assert_eq!(contents.size, album.size()?);

        commands.try_send(Command::Delete(vec![new]))?;
        let deleted = Report::Deleted {
            entries: vec![new],
            whole: true,
        };
        assert_eq!(reported.recv_timeout(TIMEOUT)?, deleted);
        let Report::Read(Some(contents)) = reported.recv_timeout(TIMEOUT)? else {
            return Err("the album was not read again".into());
        };
        assert_eq!(contents.entries, [old]);
        Ok(())
    }
}
