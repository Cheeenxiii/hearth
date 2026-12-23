//! Why a save failed, as `org.hearth.Game1` tells it.

use std::io;

/// Why the game's save is not on the storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveError {
    /// The storage is full or the quota is used up.
    NoSpace,
    /// Any other cause.
    Failed,
}

impl SaveError {
    /// The value of the property `SaveError`.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            SaveError::NoSpace => "no-space",
            SaveError::Failed => "failed",
        }
    }

    /// Classifies a failure by the I/O errors in its chain.
    pub fn of(error: &anyhow::Error) -> SaveError {
        let no_space = error
            .chain()
            .filter_map(|cause| cause.downcast_ref::<io::Error>())
            .any(|cause| matches!(cause.raw_os_error(), Some(libc::ENOSPC | libc::EDQUOT)));
        if no_space {
            SaveError::NoSpace
        } else {
            SaveError::Failed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os_error(code: i32) -> anyhow::Error {
        anyhow::Error::new(io::Error::from_raw_os_error(code))
    }

    #[test]
    fn a_full_storage_or_quota_is_no_space_through_any_context() {
        for code in [libc::ENOSPC, libc::EDQUOT] {
            let error = os_error(code)
                .context("cannot write the generation")
                .context("cannot commit");
            assert_eq!(SaveError::of(&error), SaveError::NoSpace);
        }
    }

    #[test]
    fn any_other_cause_is_a_failure() {
        assert_eq!(SaveError::of(&os_error(libc::EIO)), SaveError::Failed);
        assert_eq!(
            SaveError::of(&anyhow::anyhow!("no space left on device")),
            SaveError::Failed
        );
    }
}
