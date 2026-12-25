//! What the console cannot run: the report of `hearth-machine`, held against what the engines
//! need ([ADR 0048](../../../docs/adr/0048-what-a-machine-can-run.md), "Facts").

use std::fs;
use std::io;
use std::os::fd::AsFd as _;
use std::path::Path;

use anyhow::Context as _;
use async_io::Async;
use hearth_games::Engines;
use hearth_machine_report::Machine;
use inotify::{Inotify, WatchMask};
use tracing::{error, info};

use crate::state::Input;

/// Room for a few changes of the directory at once.
const EVENTS: usize = 1024;

/// Reports the systems beyond this machine, as soon as it is known and each time it is asked
/// again, which follows a start of the compositor.
pub async fn watch(engines: Engines, report: impl Fn(Input)) {
    let followed = match Machine::report() {
        Ok(path) => {
            follow(&path, || {
                let machine = Machine::read()
                    .inspect_err(|error| info!(%error, "nothing is known of the machine"));
                let beyond =
                    machine.map_or_else(|_| Vec::new(), |machine| engines.beyond(&machine));
                if !beyond.is_empty() {
                    info!(
                        ?beyond,
                        "the machine lacks what the engines of these systems need"
                    );
                }
                report(Input::Beyond(beyond));
            })
            .await
        }
        Err(error) => Err(error.into()),
    };
    if let Err(error) = followed {
        error!("cannot follow what the machine can run: {error:#}");
    }
}

/// Calls `changed` once, then each time that the file at `path` is written or removed.
async fn follow(path: &Path, mut changed: impl FnMut()) -> anyhow::Result<()> {
    let directory = path.parent().context("no directory")?;
    let name = path.file_name();
    fs::create_dir_all(directory).with_context(|| format!("no {}", directory.display()))?;
    let mut inotify = Inotify::init()?;
    inotify.watches().add(
        directory,
        WatchMask::MOVED_TO | WatchMask::CLOSE_WRITE | WatchMask::DELETE,
    )?;
    let readable = Async::new(inotify.as_fd().try_clone_to_owned()?)?;
    changed();
    let mut buffer = [0; EVENTS];
    loop {
        readable.readable().await?;
        let changes = match inotify.read_events(&mut buffer) {
            Ok(mut events) => events.any(|event| event.name == name),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => false,
            Err(error) => return Err(error.into()),
        };
        if changes {
            changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use futures_util::future::{self, Either};

    use super::*;

    #[test]
    fn the_report_is_read_again_each_time_it_changes() -> anyhow::Result<()> {
        let session = tempfile::tempdir()?;
        let path = session.path().join("hearth/machine.toml");
        let (seen, changes) = async_channel::unbounded::<Option<String>>();
        let next = async || {
            let limit = async_io::Timer::after(Duration::from_secs(10));
            match future::select(Box::pin(changes.recv()), limit).await {
                Either::Left((text, _)) => Ok(text?),
                Either::Right(_) => anyhow::bail!("the change was not seen"),
            }
        };
        let changing = async {
            anyhow::ensure!(next().await?.is_none());
            fs::write(path.with_extension("new"), "one")?;
            fs::rename(path.with_extension("new"), &path)?;
            anyhow::ensure!(next().await?.as_deref() == Some("one"));
            fs::remove_file(&path)?;
            anyhow::ensure!(next().await?.is_none());
            Ok(())
        };
        let following = follow(&path, || {
            let _ = seen.try_send(fs::read_to_string(&path).ok());
        });
        async_io::block_on(async {
            match future::select(Box::pin(following), Box::pin(changing)).await {
                Either::Left((ended, _)) => ended.context("no longer follows"),
                Either::Right((changed, _)) => changed,
            }
        })
    }
}
