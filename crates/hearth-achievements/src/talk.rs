//! One conversation with the service: a [`Task`] in JSON on the standard input of the
//! program, then an [`Answer`] in JSON on each line of its standard output, the last one an
//! [`Answer::End`]. What came before a cut is worth keeping.

use std::fmt;

use serde::{Deserialize, Serialize};

/// What to do, in this order. The conversation stops at the first thing that the service
/// does not answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub account: Account,
    /// Oldest first.
    #[serde(default)]
    pub unlocks: Vec<Unlock>,
    /// The digests of the games whose list is asked for.
    #[serde(default)]
    pub games: Vec<String>,
    /// The names of the pictures to write in the program's directory, as `<name>.png`.
    #[serde(default)]
    pub pictures: Vec<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Account {
    /// To sign in, which [`Answer::SignedIn`] answers.
    Password { user: String, password: String },
    /// Signed in already.
    Token { user: String, token: String },
}

/// Without the secrets, so that no log has them.
impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, user) = match self {
            Self::Password { user, .. } => ("Password", user),
            Self::Token { user, .. } => ("Token", user),
        };
        f.debug_struct(kind)
            .field("user", user)
            .finish_non_exhaustive()
    }
}

/// An achievement that was unlocked on this console.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unlock {
    pub achievement: u32,
    /// The digest of the game it was unlocked in.
    pub game: String,
    /// In seconds since 1 January 1970, by the console's clock.
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Answer {
    SignedIn(SignedIn),
    /// The service has the unlock, or will never take it: nothing is left to send.
    Sent {
        achievement: u32,
        accepted: bool,
    },
    Game(Game),
    /// A picture is in the directory.
    Picture(String),
    End(End),
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedIn {
    /// The name that requests are made with.
    pub user: String,
    /// The name to show.
    pub name: String,
    pub token: String,
}

impl fmt::Debug for SignedIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignedIn")
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

/// What the service has for a game; no achievement when it does not know it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Game {
    pub digest: String,
    /// In the order of the service.
    pub achievements: Vec<Achievement>,
    /// Those that the account has unlocked, on whatever machine.
    pub unlocked: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Achievement {
    pub id: u32,
    pub title: String,
    pub description: String,
    pub points: u32,
    pub condition: String,
    /// The name of its picture.
    pub picture: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum End {
    Done,
    /// No answer, or none that makes sense.
    Unreachable,
    /// The service asks to be left alone for a while, or has a failure of its own.
    Busy,
    /// The name or the password is wrong, or the token is worth nothing any more.
    Refused,
    /// The account cannot be used yet: its owner has to confirm an address.
    Unconfirmed,
    /// The service does not take this version of Hearth.
    Outdated,
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_task_and_its_answers_pass_through_json() -> TestResult {
        let task = Task {
            account: Account::Token {
                user: "player".to_owned(),
                token: "secret".to_owned(),
            },
            unlocks: vec![Unlock {
                achievement: 7,
                game: "0123".to_owned(),
                at: 1_800_000_000,
            }],
            games: vec!["0123".to_owned()],
            pictures: vec!["00042".to_owned()],
        };
        let text = serde_json::to_string(&task)?;
        assert_eq!(serde_json::from_str::<Task>(&text)?, task);
        for answer in [
            Answer::Sent {
                achievement: 7,
                accepted: true,
            },
            Answer::Picture("00042".to_owned()),
            Answer::End(End::Done),
        ] {
            let line = serde_json::to_string(&answer)?;
            assert!(!line.contains('\n'));
            assert_eq!(serde_json::from_str::<Answer>(&line)?, answer);
        }
        Ok(())
    }

    #[test]
    fn a_secret_is_never_printed() {
        let signed_in = SignedIn {
            user: "player".to_owned(),
            name: "Player".to_owned(),
            token: "secret".to_owned(),
        };
        let account = Account::Password {
            user: "player".to_owned(),
            password: "secret".to_owned(),
        };
        assert!(!format!("{signed_in:?} {account:?}").contains("secret"));
    }
}
