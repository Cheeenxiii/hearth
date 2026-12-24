//! How an engine ends; the statuses of `protocols/engine-manifest.md`.

use std::process::ExitCode;

/// The end of a program that was started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// The player closed the program, or it ended by itself.
    Ended,
    /// The compositor is gone.
    WaylandLost,
    /// The program ended and its files may not be on the storage.
    SaveFailed,
    /// A crash ended the program.
    Crashed,
}

impl Exit {
    pub const FAILURE: u8 = 1;
    pub const CONTENT: u8 = 2;

    pub fn status(self) -> u8 {
        match self {
            Exit::Ended => 0,
            Exit::Crashed => 3,
            Exit::WaylandLost => 6,
            Exit::SaveFailed => 7,
        }
    }
}

/// A failure, with the exit status that tells the shell what happened.
#[derive(Debug)]
pub struct Failure {
    pub status: u8,
    pub error: anyhow::Error,
}

pub trait StatusContext<T> {
    fn status(self, status: u8) -> Result<T, Failure>;
}

impl<T, E: Into<anyhow::Error>> StatusContext<T> for Result<T, E> {
    fn status(self, status: u8) -> Result<T, Failure> {
        self.map_err(|error| Failure {
            status,
            error: error.into(),
        })
    }
}

/// Logs a failure, and gives the status the engine exits with.
pub fn exit_code(outcome: Result<u8, Failure>) -> ExitCode {
    match outcome {
        Ok(status) => ExitCode::from(status),
        Err(Failure { status, error }) => {
            tracing::error!("{error:#}");
            ExitCode::from(status)
        }
    }
}
