//! The profile the shell shows: the current one of `hearth-library`, which
//! the shell creates on a console that has none.

use hearth_library::{Library, Profile, Result};

/// The picture of the first profile.
const FIRST_AVATAR: &str = "default";

/// The console's current profile, created if the console has none.
pub fn current(library: &Library) -> Result<Profile> {
    match library.current_profile()? {
        Some(profile) => Ok(profile),
        None => library.create_profile(FIRST_AVATAR),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn a_console_without_a_profile_gets_one_and_keeps_it()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let data = tempfile::tempdir()?;
        let library = Library::open(
            data.path(),
            &data.path().join("catalog"),
            Path::new(hearth_library::DISC_READER),
        )?;
        let first = current(&library)?;
        assert_eq!(current(&library)?, first);

        let second = library.create_profile(FIRST_AVATAR)?;
        library.set_current_profile(&second.id)?;
        assert_eq!(current(&library)?, second);
        assert_eq!(library.profiles()?, [first, second]);
        Ok(())
    }
}
