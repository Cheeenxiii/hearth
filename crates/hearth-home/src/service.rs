//! The service that runs: what its parts share, and what it answers the terminal.

use std::io;
use std::path;

use crate::control::{Answer, Connection, Request, Status};
use crate::disk;
use crate::reach::Reach;
use crate::settings::{Settings, Size};

/// The version of the program.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// A service with the settings it was started with.
#[derive(Debug)]
pub struct Service {
    settings: Settings,
    reach: Reach,
}

impl Service {
    /// The service of `settings`, once they are prepared.
    pub fn new(settings: Settings) -> io::Result<Self> {
        let settings = Settings {
            data: path::absolute(&settings.data)?,
            games: settings.games.map(path::absolute).transpose()?,
            ..settings
        };
        let service = Self {
            reach: Reach::new(settings.allow.clone()),
            settings,
        };
        service.announce();
        Ok(service)
    }

    /// Answers a command of the terminal.
    pub fn answer(&self, connection: &mut Connection, request: Request) -> io::Result<()> {
        let answer = match request {
            Request::Status => match self.status() {
                Ok(status) => Answer::Status(status),
                Err(error) => Answer::Failed {
                    reason: format!(
                        "Cannot read the room left in {}: {error}",
                        self.settings.data.display()
                    ),
                },
            },
        };
        connection.send(&answer)
    }

    fn status(&self) -> io::Result<Status> {
        Ok(Status {
            version: VERSION.to_owned(),
            name: self.settings.name.to_string(),
            data: self.settings.data.clone(),
            room: disk::room(&self.settings.data)?,
            games: self.settings.games.clone(),
            networks: self.networks(),
        })
    }

    fn networks(&self) -> Vec<String> {
        self.reach
            .others()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    /// Says in the log what the service was started with.
    fn announce(&self) {
        let Settings {
            data,
            games,
            name,
            history_limit: Size(limit),
            ..
        } = &self.settings;
        tracing::info!(
            "hearth-home {VERSION}, \"{name}\", keeps its data in {}",
            data.display()
        );
        if let Some(games) = games {
            tracing::info!("reads the games of {}", games.display());
        }
        tracing::info!("earlier saves may take {}", Size(*limit));
        let networks = self.networks();
        if !networks.is_empty() {
            tracing::info!(
                "answers these addresses besides the private ones: {}",
                networks.join(", ")
            );
        }
        tracing::warn!("this version cannot be paired with a console yet");
    }
}
