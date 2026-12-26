use std::io;

pub type Result<T> = std::result::Result<T, Error>;

/// Why a computer did not do what it was asked.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// It is off, not on this network, or something there refuses the connection.
    #[error("the computer does not answer: {0}")]
    Unreachable(curl::Error),
    /// Another machine has its address while it sleeps, or the program on it was installed
    /// again.
    #[error("the computer is not the one that was paired")]
    OtherComputer,
    /// It forgot the console, or the player removed the console there.
    #[error("the computer does not know this console")]
    NotPaired,
    /// Its own words, for the journal.
    #[error("the computer refused, with status {status}: {message}")]
    Refused { status: u32, message: String },
    #[error("the computer gave an answer that makes no sense: {0}")]
    Invalid(String),
    #[error("the digits typed on the computer were not those of the console")]
    WrongPin,
    #[error("the digits were not typed in time")]
    Expired,
    /// A request of the pairing failed. The library knows no more; what sent it does.
    #[error("a request of the pairing had no answer")]
    NoAnswer,
    #[error("the pairing did not end: {0}")]
    Pairing(&'static str),
    /// It has this one open, and only one at a time.
    #[error("the computer has another game open, number {0}")]
    OtherGame(u32),
    /// The step of the library's that failed, and its code.
    #[error("the stream did not start: {stage} failed with {code}")]
    Stream { stage: String, code: i32 },
    #[error("cannot load the library of the protocol: {0}")]
    Library(#[from] libloading::Error),
    #[error(transparent)]
    Curl(#[from] curl::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl Error {
    /// What a status other than 200 means.
    pub(crate) fn refused(status: u32, message: String) -> Self {
        match status {
            401 => Self::NotPaired,
            _ => Self::Refused { status, message },
        }
    }
}
