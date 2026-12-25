//! Profile ids: random UUIDs, which name the directories of a player's saves.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::{Uuid, Variant, Version};

/// The id of a player profile ([ADR 0029](../../../docs/adr/0029-player-profiles.md)).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct ProfileId(Uuid);

impl ProfileId {
    /// The id of a new profile, never given before.
    pub fn generate() -> Self {
        Self(Uuid::new_v4())
    }
}

impl fmt::Display for ProfileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.simple().fmt(f)
    }
}

impl fmt::Debug for ProfileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ProfileId({self})")
    }
}

#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[error("invalid profile id {0:?}: a random UUID in 32 lowercase hexadecimal digits expected")]
pub struct InvalidProfileId(pub String);

impl FromStr for ProfileId {
    type Err = InvalidProfileId;

    /// Accepts only what `Display` writes, so that an id has one directory name.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::try_parse(s)
            .ok()
            .filter(|uuid| {
                uuid.get_version() == Some(Version::Random)
                    && uuid.get_variant() == Variant::RFC4122
            })
            .map(Self)
            .filter(|id| id.to_string() == s)
            .ok_or_else(|| InvalidProfileId(s.to_owned()))
    }
}

impl TryFrom<String> for ProfileId {
    type Error = InvalidProfileId;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<ProfileId> for String {
    fn from(id: ProfileId) -> Self {
        id.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "936da01f9abd4d9d80c702af85c822a8";

    #[test]
    fn generated_ids_differ_and_round_trip() -> Result<(), InvalidProfileId> {
        let id = ProfileId::generate();
        assert_ne!(id, ProfileId::generate());
        assert_eq!(id.to_string().parse::<ProfileId>()?, id);
        Ok(())
    }

    #[test]
    fn display_and_from_str_round_trip() -> Result<(), InvalidProfileId> {
        let id: ProfileId = ID.parse()?;
        assert_eq!(id.to_string(), ID);
        assert_eq!(format!("{id:?}"), format!("ProfileId({ID})"));
        Ok(())
    }

    #[test]
    fn from_str_accepts_only_the_canonical_form_of_a_random_uuid() {
        for text in [
            "",
            ".removed",
            &ID[..31],
            &format!("{ID}0"),
            &ID.to_uppercase(),
            "936da01f-9abd-4d9d-80c7-02af85c822a8",
            "{936da01f-9abd-4d9d-80c7-02af85c822a8}",
            "urn:uuid:936da01f-9abd-4d9d-80c7-02af85c822a8",
            "00000000000000000000000000000000",
            "936da01f9abd1d9d80c702af85c822a8",
            "936da01f9abd4d9dc0c702af85c822a8",
            "g36da01f9abd4d9d80c702af85c822a8",
        ] {
            assert_eq!(
                text.parse::<ProfileId>(),
                Err(InvalidProfileId(text.to_owned())),
                "{text:?}"
            );
        }
    }
}
