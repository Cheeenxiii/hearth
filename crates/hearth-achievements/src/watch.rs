//! The file of the achievements that an engine watches
//! ([protocols/achievements.md](../../../protocols/achievements.md)).

use serde::{Deserialize, Serialize};

const FORMAT: u32 = 1;

/// The achievements that the player of a game has not unlocked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchList {
    format: u32,
    #[serde(rename = "achievement", default)]
    pub achievements: Vec<Watched>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watched {
    pub id: u32,
    /// When it is unlocked, in the language of `rcheevos`.
    pub condition: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error(transparent)]
    Malformed(#[from] toml::de::Error),
    #[error("format {0} is not known")]
    Format(u32),
}

impl WatchList {
    pub fn new(achievements: Vec<Watched>) -> Self {
        Self {
            format: FORMAT,
            achievements,
        }
    }

    pub fn read(text: &str) -> Result<Self, ReadError> {
        #[derive(Deserialize)]
        struct Header {
            format: u32,
        }
        let Header { format } = toml::from_str(text)?;
        if format != FORMAT {
            return Err(ReadError::Format(format));
        }
        Ok(toml::from_str(text)?)
    }

    pub fn write(&self) -> Result<String, toml::ser::Error> {
        toml::to_string(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_list_is_read_as_it_was_written() -> TestResult {
        let list = WatchList::new(vec![Watched {
            id: u32::MAX,
            condition: "0xH0010=1.10._0xH0011>=d0xH0011".to_owned(),
        }]);
        assert_eq!(WatchList::read(&list.write()?)?, list);
        let empty = WatchList::new(Vec::new());
        assert_eq!(WatchList::read(&empty.write()?)?, empty);
        Ok(())
    }

    #[test]
    fn a_later_format_is_told_from_a_damaged_file() {
        let later = "format = 2\nachievement = \"elsewhere\"";
        assert!(matches!(WatchList::read(later), Err(ReadError::Format(2))));
        let damaged = "format = 1\nachievement = \"elsewhere\"";
        assert!(matches!(
            WatchList::read(damaged),
            Err(ReadError::Malformed(_))
        ));
    }
}
