//! One of the clients, served in the background, and what it reports.

use std::fmt::Debug;
use std::pin::pin;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use async_channel::{Receiver, Sender};
use async_io::Timer;
use futures_util::future::{self, Either};

/// The longest wait for a report: a machine without hardware virtualization is slow, and
/// NetworkManager tries a refused password several times.
const TIMEOUT: Duration = Duration::from_secs(90);

pub struct Service<C, E> {
    commands: Sender<C>,
    events: Receiver<E>,
}

impl<C, E: Debug> Service<C, E> {
    pub fn new(commands: Sender<C>, events: Receiver<E>) -> Self {
        Self { commands, events }
    }

    pub async fn send(&self, command: C) -> Result<()> {
        self.commands
            .send(command)
            .await
            .ok()
            .context("the client stopped")
    }

    /// Checks that `breaks` finds nothing wrong in the events of the next `time`.
    pub async fn stays(
        &self,
        what: &str,
        time: Duration,
        mut breaks: impl FnMut(&E) -> bool,
    ) -> Result<()> {
        let search = async {
            loop {
                match self.events.recv().await {
                    Ok(event) if breaks(&event) => bail!("{what}: {event:?}"),
                    Ok(_) => {}
                    Err(_) => bail!("the client stopped"),
                }
            }
        };
        match future::select(pin!(search), Timer::after(time)).await {
            Either::Left((broken, _)) => broken,
            Either::Right(_) => {
                println!("check={what}");
                Ok(())
            }
        }
    }

    /// Waits for an event that `find` takes something from.
    pub async fn wait<T>(&self, what: &str, mut find: impl FnMut(&E) -> Option<T>) -> Result<T> {
        let mut last = None;
        let search = async {
            loop {
                let event = self.events.recv().await.context("the client stopped")?;
                if let Some(found) = find(&event) {
                    return Ok(found);
                }
                last = Some(event);
            }
        };
        let found = match future::select(pin!(search), Timer::after(TIMEOUT)).await {
            Either::Left((found, _)) => Some(found),
            Either::Right(_) => None,
        };
        match found {
            Some(found) => {
                println!("check={what}");
                found
            }
            None => bail!("{what}: nothing after {TIMEOUT:?}; last report: {last:?}"),
        }
    }
}
