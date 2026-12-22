//! Recognising a Nintendo 3DS game its console's keys still protect.
//!
//! A 3DS title is an NCCH: a signature of 0x100 bytes, the magic `NCCH`, then a header that
//! is never encrypted and whose flags state whether the rest is. A cartridge image is an
//! NCSD, a table of up to eight of them of which the first is the game. Hearth holds no
//! console key, so it plays a title only when its owner has decrypted it. A homebrew
//! program (`3DSX`) is never encrypted.

use std::io::{self, Read};

use hearth_games::SystemId;

use crate::format::GameFormat;
use crate::package::{PackageError, from_io};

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

/// Checks that the game file `open` gives, read from its start, is not encrypted. Reads only
/// its headers, and opens only the files of a system whose games may be encrypted.
pub(crate) fn check<R: Read>(
    format: GameFormat,
    open: impl FnOnce() -> Result<R, PackageError>,
) -> Result<(), PackageError> {
    if format.system != SystemId::N3ds {
        return Ok(());
    }
    let mut game = open()?;
    let mut start = [0; HEADER];
    game.read_exact(&mut start).map_err(from_io)?;
    if start.starts_with(b"3DSX") {
        return Ok(());
    }
    if magic(&start) != b"NCSD" {
        return check_title(&start);
    }
    let [a, b, c, d] = [0, 1, 2, 3].map(|byte| start[FIRST_PARTITION + byte]);
    let offset = u64::from(u32::from_le_bytes([a, b, c, d])) * MEDIA_UNIT;
    let gap = offset
        .checked_sub(HEADER as u64)
        .filter(|_| offset <= PARTITION_LIMIT)
        .ok_or(PackageError::Damaged)?;
    io::copy(&mut game.by_ref().take(gap), &mut io::sink()).map_err(from_io)?;
    let mut title = [0; HEADER];
    game.read_exact(&mut title).map_err(from_io)?;
    check_title(&title)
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
    use super::*;
    use crate::format::game_format;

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

    fn check_file(name: &str, bytes: &[u8]) -> Result<(), PackageError> {
        let format = game_format(name).ok_or(PackageError::NotRecognised)?;
        check(format, || Ok(bytes))
    }

    #[test]
    fn decrypted_games_and_homebrew_are_accepted() {
        assert_eq!(check_file("a.cxi", &title(NO_CRYPTO)), Ok(()));
        let image = cartridge(0x20, &title(NO_CRYPTO | 2));
        assert_eq!(check_file("a.3ds", &image), Ok(()));
        assert_eq!(check_file("a.cci", &image), Ok(()));
        let mut homebrew = b"3DSX".to_vec();
        homebrew.resize(HEADER, 0);
        assert_eq!(check_file("a.3dsx", &homebrew), Ok(()));
    }

    #[test]
    fn encrypted_games_are_refused() {
        for flags in [0, 1, 0x20] {
            let encrypted = Err(PackageError::Encrypted);
            assert_eq!(check_file("a.cxi", &title(flags)), encrypted);
            let image = cartridge(0x20, &title(flags));
            assert_eq!(check_file("a.3ds", &image), encrypted);
        }
    }

    #[test]
    fn malformed_files_are_refused() {
        let image = cartridge(0x20, &title(NO_CRYPTO));
        let damaged = Err(PackageError::Damaged);
        assert_eq!(check_file("a.3ds", &image[..0x100]), damaged);
        assert_eq!(check_file("a.3ds", &image[..0x4100]), damaged);
        for partition in [0u32, u32::MAX] {
            let mut image = image.clone();
            image[FIRST_PARTITION..FIRST_PARTITION + 4].copy_from_slice(&partition.to_le_bytes());
            assert_eq!(check_file("a.3ds", &image), damaged);
        }
        assert_eq!(
            check_file("a.3ds", &[0; HEADER]),
            Err(PackageError::NotRecognised)
        );
    }

    #[test]
    fn games_of_other_systems_are_not_opened() -> Result<(), PackageError> {
        let format = game_format("a.gba").ok_or(PackageError::NotRecognised)?;
        check(format, || Err::<&[u8], _>(PackageError::Unreadable))
    }
}
