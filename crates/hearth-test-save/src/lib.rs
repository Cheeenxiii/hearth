//! Test support: what the test games leave in their save directory. The save
//! container of `hearth-emu` is read independently of the engine's code, so
//! that a test checks the format and not only a round trip.

use std::fs;
use std::path::{Path, PathBuf};

/// The file that `tests/windows/game.c` writes beside its program.
pub fn windows_picture(save_dir: &Path) -> PathBuf {
    save_dir.join("game/picture")
}

/// The same, once `tests/windows/game.wxs` installed the program.
pub fn installed_windows_picture(save_dir: &Path) -> PathBuf {
    save_dir.join("environment/drive_c/Program Files/Hearth Test/picture")
}

/// The file `name` of those `tests/windows/game.c` writes in the directory
/// Windows gives programs for their data.
pub fn windows_data(save_dir: &Path, name: &str) -> PathBuf {
    save_dir
        .join("environment/drive_c/users/steamuser/AppData/Roaming/Hearth Test")
        .join(name)
}

/// The save memory in the newest valid generation of the engine's save
/// container (`save.0`, `save.1`): `HEARTHSV`, version, generation, media
/// count, then per medium its kind and length, and a CRC-32 at the end.
pub fn saved_ram(save_dir: &Path) -> Option<Vec<u8>> {
    ["save.0", "save.1"]
        .iter()
        .filter_map(|slot| parse_container(&fs::read(save_dir.join(slot)).ok()?))
        .max_by_key(|(generation, _)| *generation)
        .and_then(|(_, save_ram)| save_ram)
}

fn parse_container(bytes: &[u8]) -> Option<(u64, Option<Vec<u8>>)> {
    let (body, crc) = bytes.split_at_checked(bytes.len().checked_sub(4)?)?;
    if crc32(body).to_le_bytes() != crc || body.get(..8)? != b"HEARTHSV" {
        return None;
    }
    let u32_at = |at: usize| Some(u32::from_le_bytes(body.get(at..at + 4)?.try_into().ok()?));
    let u64_at = |at: usize| Some(u64::from_le_bytes(body.get(at..at + 8)?.try_into().ok()?));
    let generation = u64_at(12)?;
    let mut at = 24;
    let mut save_ram = None;
    for _ in 0..u32_at(20)? {
        let kind = u32_at(at)?;
        let len = usize::try_from(u64_at(at + 4)?).ok()?;
        let data = body.get(at + 12..at + 12 + len)?;
        if kind == 0 {
            save_ram = Some(data.to_vec());
        }
        at += 12 + len;
    }
    Some((generation, save_ram))
}

/// CRC-32 (IEEE), bit by bit.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}
