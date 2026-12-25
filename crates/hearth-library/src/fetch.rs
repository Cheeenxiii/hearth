//! Downloading files, which the library leaves to whoever has the network.

use std::path::Path;

/// Downloads files apart from the console.
pub trait Fetcher: Send + Sync {
    /// Downloads `url`, an `https` address, to `file`, of at most `limit` bytes. Goes on with
    /// what is there. Looks at `is_stopped` now and then, and ends once it is true.
    fn fetch(
        &self,
        url: &str,
        file: &Path,
        limit: u64,
        is_stopped: &dyn Fn() -> bool,
    ) -> Result<(), FetchFailed>;
}

/// Why a file was not downloaded.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum FetchFailed {
    #[error("the server cannot be reached")]
    Unreachable,
    #[error("the server does not have the file, or has a longer one")]
    NotGiven,
    #[error("it was stopped")]
    Stopped,
    #[error("the console could not download it")]
    Failed,
}

/// The address of the file at `path`, a plain relative path, below `directory`.
pub(crate) fn address_of(directory: &str, path: &str) -> String {
    let mut address = format!("{}/", directory.trim_end_matches('/'));
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            address.push(byte.into());
        } else {
            address.push_str(&format!("%{byte:02X}"));
        }
    }
    address
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_holds_any_name_of_a_file() {
        assert_eq!(
            address_of("https://example.org/a", "b/films-2.toml"),
            "https://example.org/a/b/films-2.toml"
        );
        assert_eq!(
            address_of("https://example.org/a/", "50% é?.zip"),
            "https://example.org/a/50%25%20%C3%A9%3F.zip"
        );
    }
}
