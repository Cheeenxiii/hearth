//! Recognising a Nintendo 3DS game its console's keys still protect.
//!
//! A 3DS title is an NCCH: a signature of 0x100 bytes, the magic `NCCH`, then a header that
//! is never encrypted and whose flags state whether the rest is. A cartridge image is an
//! NCSD, a table of up to eight of them of which the first is the game. Hearth holds no
//! console key, so it plays a title only when its owner has decrypted it. A homebrew
//! program (`3DSX`) is never encrypted.

use crate::files::{Folder, Found};
use crate::package::PackageError;

const HEADER: usize = 0x200;
/// Unit of the offsets of an NCSD partition table, in bytes.
const MEDIA_UNIT: u64 = 0x200;
/// Offsets in both headers.
const MAGIC: usize = 0x100;
/// Offset of the first partition in the partition table of an NCSD.
const FIRST_PARTITION: usize = 0x120;
/// Offset of the byte of the NCCH flags that describes its encryption.
const CRYPTO_FLAGS: usize = 0x18f;
const NO_CRYPTO: u8 = 1 << 2;
/// Furthest first partition read: cartridge images hold it at 0x4000, and a game inside an
/// archive is decompressed up to it.
const PARTITION_LIMIT: u64 = 1024 * 1024;

/// Checks that the title in the file `entry` of `folder` is not encrypted, from its headers.
pub(crate) fn check(entry: &Found, folder: &mut dyn Folder) -> Result<(), PackageError> {
    let start = header(entry, 0, folder)?;
    if start.starts_with(b"3DSX") {
        return Ok(());
    }
    if magic(&start) != b"NCSD" {
        return check_title(&start);
    }
    let [a, b, c, d] = [0, 1, 2, 3].map(|byte| start[FIRST_PARTITION + byte]);
    let offset = u64::from(u32::from_le_bytes([a, b, c, d])) * MEDIA_UNIT;
    if !(HEADER as u64..=PARTITION_LIMIT).contains(&offset) {
        return Err(PackageError::Damaged);
    }
    check_title(&header(entry, offset, folder)?)
}

fn header(
    entry: &Found,
    offset: u64,
    folder: &mut dyn Folder,
) -> Result<[u8; HEADER], PackageError> {
    folder
        .read_at(entry, offset, HEADER as u64)?
        .try_into()
        .map_err(|_| PackageError::Damaged)
}

fn magic(header: &[u8; HEADER]) -> &[u8] {
    &header[MAGIC..MAGIC + 4]
}

fn check_title(header: &[u8; HEADER]) -> Result<(), PackageError> {
    if magic(header) != b"NCCH" {
        return Err(PackageError::NotRecognised);
    }
    if header[CRYPTO_FLAGS] & NO_CRYPTO == 0 {
        return Err(PackageError::Encrypted);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use hearth_games::SystemId;

    use super::*;
    use crate::files::At;

    /// A folder of one file.
    struct OneFile<'a>(&'a [u8]);

    impl Folder for OneFile<'_> {
        fn find(&mut self, _: &str) -> Result<Option<Found>, PackageError> {
            Ok(None)
        }

        fn read_at(&mut self, _: &Found, at: u64, limit: u64) -> Result<Vec<u8>, PackageError> {
            let rest = self.0.get(at as usize..).unwrap_or_default();
            Ok(rest[..rest.len().min(limit as usize)].to_vec())
        }

        fn system_of_chd(&mut self, _: &Found) -> Result<Option<SystemId>, PackageError> {
            Ok(None)
        }
    }

    fn check_file(bytes: &[u8]) -> Result<(), PackageError> {
        let entry = Found {
            at: At::Entry(0),
            size: bytes.len() as u64,
            version: 0,
        };
        check(&entry, &mut OneFile(bytes))
    }

    fn title(flags: u8) -> Vec<u8> {
        let mut header = vec![0; HEADER];
        header[MAGIC..MAGIC + 4].copy_from_slice(b"NCCH");
        header[CRYPTO_FLAGS] = flags;
        header
    }

    fn cartridge(partition: u32, title: &[u8]) -> Vec<u8> {
        let mut image = vec![0; HEADER];
        image[MAGIC..MAGIC + 4].copy_from_slice(b"NCSD");
        image[FIRST_PARTITION..FIRST_PARTITION + 4].copy_from_slice(&partition.to_le_bytes());
        image.resize(partition as usize * HEADER, 0);
        image.extend(title);
        image
    }

    #[test]
    fn decrypted_games_and_homebrew_are_accepted() {
        assert_eq!(check_file(&title(NO_CRYPTO)), Ok(()));
        assert_eq!(check_file(&cartridge(0x20, &title(NO_CRYPTO | 2))), Ok(()));
        let mut homebrew = b"3DSX".to_vec();
        homebrew.resize(HEADER, 0);
        assert_eq!(check_file(&homebrew), Ok(()));
    }

    #[test]
    fn encrypted_games_are_refused() {
        for flags in [0, 1, 0x20] {
            let encrypted = Err(PackageError::Encrypted);
            assert_eq!(check_file(&title(flags)), encrypted);
            assert_eq!(check_file(&cartridge(0x20, &title(flags))), encrypted);
        }
    }

    #[test]
    fn malformed_files_are_refused() {
        let image = cartridge(0x20, &title(NO_CRYPTO));
        let damaged = Err(PackageError::Damaged);
        assert_eq!(check_file(&image[..0x100]), damaged);
        assert_eq!(check_file(&image[..0x4100]), damaged);
        for partition in [0u32, u32::MAX] {
            let mut image = image.clone();
            image[FIRST_PARTITION..FIRST_PARTITION + 4].copy_from_slice(&partition.to_le_bytes());
            assert_eq!(check_file(&image), damaged);
        }
        assert_eq!(check_file(&[0; HEADER]), Err(PackageError::NotRecognised));
    }
}
