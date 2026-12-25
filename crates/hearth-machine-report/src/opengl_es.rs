use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// A version of OpenGL ES.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct OpenGlEs {
    pub major: u32,
    pub minor: u32,
}

impl fmt::Display for OpenGlEs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

impl FromStr for OpenGlEs {
    type Err = String;

    fn from_str(version: &str) -> Result<Self, String> {
        version
            .split_once('.')
            .and_then(|(major, minor)| {
                Some(Self {
                    major: major.parse().ok()?,
                    minor: minor.parse().ok()?,
                })
            })
            .ok_or_else(|| format!("{version:?} is not a version, such as 3.2"))
    }
}

impl TryFrom<String> for OpenGlEs {
    type Error = String;

    fn try_from(version: String) -> Result<Self, String> {
        version.parse()
    }
}

impl From<OpenGlEs> for String {
    fn from(version: OpenGlEs) -> Self {
        version.to_string()
    }
}
