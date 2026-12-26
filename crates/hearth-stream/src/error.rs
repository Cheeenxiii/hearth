use crate::message::Reason;

pub type Result<T> = std::result::Result<T, Error>;

/// Why a session does not start.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the key of this console is not one of P-256 in PKCS#8")]
    Key,
    #[error("the other end's half of the exchange makes no sense: {0}")]
    Exchange(String),
    /// It has no channel for the picture, or none that takes what is encoded here.
    #[error("the other end does not take these pictures")]
    Codec,
    #[error("an address cannot be used: {0}")]
    Address(String),
    #[error("{0} of the other end makes no sense")]
    Message(&'static str),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// How a session ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    /// This end left.
    Left,
    /// The other end left, and said why.
    Goodbye(Reason),
    /// The other end closed the connection without a word, as a page that is closed does.
    Closed,
    /// Nothing came from the other end for 3 seconds.
    Silent,
    /// The other end never connected.
    NeverCame,
    /// The other end does not have the certificate that was expected.
    Stranger,
    /// The other end speaks another version of the protocol, or breaks it.
    NotUnderstood,
    /// The connection failed, in the words of the library.
    Failed(String),
}
