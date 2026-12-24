//! The console a disc is for, told from what it holds.

use std::ffi::OsStr;
use std::fs;
use std::io::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;

use flate2::Compression;
use flate2::write::DeflateEncoder;
use hearth_games::SystemId;
use hearth_library::{DriveContents, Interrupt, Library, Place, Reason};
use sha1::{Digest as _, Sha1};

mod image;

use image::{RAW_SECTOR, SECTOR, SECTORS, TRACK, VOLUME, cd_chd, chd, iso, playstation, raw, zip};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn psp() -> Vec<u8> {
    iso("PSP GAME", None)
}

fn sheet(kind: &str, start: &str) -> Vec<u8> {
    format!("FILE \"disc.bin\" BINARY\n  TRACK 01 {kind}\n    INDEX 01 {start}\n").into_bytes()
}

/// Blocks of two sectors, all compressed but the first.
fn cso(image: &[u8]) -> Result<Vec<u8>, std::io::Error> {
    const BLOCK: usize = 2 * SECTOR;
    let mut padded = image.to_vec();
    padded.resize(image.len().next_multiple_of(BLOCK), 0);
    let blocks = padded.len() / BLOCK;
    let mut header = b"CISO\x18\0\0\0".to_vec();
    header.extend((padded.len() as u64).to_le_bytes());
    header.extend((BLOCK as u32).to_le_bytes());
    header.extend([1, 0, 0, 0]);
    let mut body = Vec::new();
    let start = header.len() + 4 * (blocks + 1);
    for (index, block) in padded.chunks_exact(BLOCK).enumerate() {
        let stored = if index == 0 { 1 << 31 } else { 0 };
        header.extend(((start + body.len()) as u32 | stored).to_le_bytes());
        if index == 0 {
            body.extend(block);
        } else {
            let mut encoder = DeflateEncoder::new(&mut body, Compression::default());
            encoder.write_all(block)?;
            encoder.finish()?;
        }
    }
    header.extend(((start + body.len()) as u32).to_le_bytes());
    header.extend(body);
    Ok(header)
}

fn open(data: &Path, catalog: &Path) -> hearth_library::Result<Library> {
    let disc_reader = Path::new(env!("CARGO_BIN_EXE_hearth-disc"));
    Library::open(data, catalog, disc_reader)
}

/// What the library finds on a drive that holds `files`, on a console that plays the games
/// of `systems`, and the systems of the games it then imports.
fn found(
    files: &[(&str, &[u8])],
    systems: &[SystemId],
) -> Result<(DriveContents, Vec<SystemId>), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let [drive, data, catalog] = ["drive", "data", "catalog"].map(|name| dir.path().join(name));
    for dir in [&drive, &data, &catalog] {
        fs::create_dir(dir)?;
    }
    for (name, bytes) in files {
        fs::write(drive.join(name), bytes)?;
    }
    let library = open(&data, &catalog)?;
    let contents = library
        .scan(&[drive], systems, &Interrupt::new(), |_| {})?
        .ok_or("interrupted")?;
    let report = library.import(&contents.games, Place::Console, &Interrupt::new(), |_| {});
    assert_eq!(report.not_imported.len(), 0);
    let games = library.games()?.iter().map(|game| game.system).collect();
    Ok((contents, games))
}

const BOTH: &[SystemId] = &[SystemId::Ps1, SystemId::Psp];

#[track_caller]
fn assert_system(files: &[(&str, &[u8])], system: Option<SystemId>) -> TestResult {
    let names: Vec<_> = files.iter().map(|(name, _)| name).collect();
    let (contents, games) = found(files, BOTH)?;
    assert_eq!(games, Vec::from_iter(system), "{names:?}");
    let refused: Vec<_> = contents.refused.iter().map(|one| one.reason).collect();
    let expected = match system {
        Some(_) => vec![],
        None => vec![Reason::NotRecognised],
    };
    assert_eq!(refused, expected, "{names:?}");
    Ok(())
}

#[test]
fn the_disc_of_a_sheet_is_told_in_every_size_of_sector() -> TestResult {
    let playstation = playstation();
    let raw = raw(&playstation, 2);
    let short: Vec<u8> = raw
        .chunks_exact(RAW_SECTOR)
        .flat_map(|sector| &sector[16..])
        .copied()
        .collect();
    let late = [vec![0; 2 * RAW_SECTOR], raw.clone()].concat();
    for (kind, start, track) in [
        ("MODE2/2352", "00:00:00", &raw),
        ("MODE2/2352", "00:00:02", &late),
        ("MODE1/2352", "00:00:00", &self::raw(&playstation, 1)),
        ("MODE1/2048", "00:00:00", &playstation),
        ("MODE2/2336", "00:00:00", &short),
    ] {
        let files: [(&str, &[u8]); 2] = [("disc.cue", &sheet(kind, start)), ("disc.bin", track)];
        assert_system(&files, Some(SystemId::Ps1))?;
    }
    Ok(())
}

#[test]
fn a_disc_of_another_console_is_refused() -> TestResult {
    let bin = |image: Vec<u8>| raw(&image, 1);
    let sheet = sheet("MODE1/2352", "00:00:00");
    for track in [
        bin(iso("SEGA SEGASATURN", None)),
        bin(iso(
            "PLAYSTATION",
            Some("BOOT2 = cdrom0:\\SLUS_200.01;1\r\n"),
        )),
        bin(vec![0; SECTORS * SECTOR]),
        b"short".to_vec(),
    ] {
        assert_system(&[("disc.cue", &sheet), ("disc.bin", &track)], None)?;
    }
    assert_system(&[("disc.iso", &iso("PLAYSTATION", None))], None)?;
    assert_system(&[("disc.iso", b"")], None)?;
    assert_system(&[("disc.cso", b"")], None)?;
    assert_system(&[("disc.cso", &cso(&playstation())?)], None)?;
    let saturn = raw(&iso("SEGA SEGASATURN", None), 1);
    assert_system(&[("disc.chd", &cd_chd(&saturn, RAW_SECTOR, TRACK))], None)?;
    let music = TRACK.replace("MODE2_RAW", "AUDIO");
    assert_system(&[("disc.chd", &cd_chd(&saturn, RAW_SECTOR, &music))], None)
}

/// The first games have no file that names their program.
#[test]
fn an_early_playstation_disc_is_known() -> TestResult {
    let track = raw(&iso("PLAYSTATION", None), 2);
    let sheet = sheet("MODE2/2352", "00:00:00");
    assert_system(
        &[("disc.cue", &sheet), ("disc.bin", &track)],
        Some(SystemId::Ps1),
    )
}

#[test]
fn a_psp_disc_is_known_as_it_is_and_compressed() -> TestResult {
    let image = psp();
    assert_system(&[("disc.iso", &image)], Some(SystemId::Psp))?;
    assert_system(&[("disc.cso", &cso(&image)?)], Some(SystemId::Psp))
}

#[test]
fn a_chd_file_is_for_the_console_of_its_disc() -> TestResult {
    let track = raw(&playstation(), 2);
    let file = cd_chd(&track, RAW_SECTOR, TRACK);
    assert_system(&[("disc.chd", &file)], Some(SystemId::Ps1))?;

    let gap = TRACK
        .replace("PREGAP:0", "PREGAP:3")
        .replace("PGTYPE:MODE1", "PGTYPE:VMODE2_RAW");
    let late = [vec![0; 3 * RAW_SECTOR], track].concat();
    let file = cd_chd(&late, RAW_SECTOR, &gap);
    assert_system(&[("disc.chd", &file)], Some(SystemId::Ps1))?;

    let data = TRACK.replace("MODE2_RAW", "MODE1");
    let file = cd_chd(&psp(), SECTOR, &data);
    assert_system(&[("disc.chd", &file)], Some(SystemId::Psp))?;
    let file = chd(&psp(), SECTOR, b"DVD ", "");
    assert_system(&[("disc.chd", &file)], Some(SystemId::Psp))
}

/// A disc that `chdman` compressed with each codec, given alone: `createcd` for the sectors
/// of [`playstation`] in mode 2, `createdvd` for [`psp`]. Some of their hunks refer to an
/// earlier one.
const COMPRESSED: [(&str, &[u8], SystemId); 9] = [
    ("cdfl", include_bytes!("discs/cdfl.chd"), SystemId::Ps1),
    ("cdlz", include_bytes!("discs/cdlz.chd"), SystemId::Ps1),
    ("cdzl", include_bytes!("discs/cdzl.chd"), SystemId::Ps1),
    ("cdzs", include_bytes!("discs/cdzs.chd"), SystemId::Ps1),
    ("flac", include_bytes!("discs/flac.chd"), SystemId::Psp),
    ("huff", include_bytes!("discs/huff.chd"), SystemId::Psp),
    ("lzma", include_bytes!("discs/lzma.chd"), SystemId::Psp),
    ("zlib", include_bytes!("discs/zlib.chd"), SystemId::Psp),
    ("zstd", include_bytes!("discs/zstd.chd"), SystemId::Psp),
];

#[test]
fn a_chd_file_is_read_in_every_codec() -> TestResult {
    for (codec, file, system) in COMPRESSED {
        assert_system(&[(&format!("{codec}.chd"), file)], Some(system))?;
    }
    Ok(())
}

#[test]
fn a_damaged_chd_file_is_refused() -> TestResult {
    let whole = cd_chd(&raw(&playstation(), 2), RAW_SECTOR, TRACK);
    for size in [8, whole.len() / 2] {
        let file = whole[..size].to_vec();
        let (contents, games) = found(&[("disc.chd", &file)], BOTH)?;
        assert!(games.is_empty());
        assert_eq!(contents.refused[0].reason, Reason::Damaged, "{size}");
    }
    Ok(())
}

/// Any byte of a file may be wrong, and may crash its reader: the library goes on.
#[test]
fn no_byte_of_a_chd_file_stops_the_library() -> TestResult {
    let plain = cd_chd(&raw(&playstation(), 2), RAW_SECTOR, TRACK);
    // The header, the map and the description, then every part of compressed files.
    let mut wrong: Vec<(&str, &[u8], usize)> = vec![("plain", &plain, 260)];
    wrong.extend(
        COMPRESSED
            .iter()
            .filter(|(codec, ..)| ["cdlz", "zstd"].contains(codec))
            .map(|(codec, file, _)| (*codec, *file, file.len())),
    );
    let mut files = Vec::new();
    for (name, whole, end) in wrong {
        for at in 8..end {
            for value in [0, 4, 0xFF] {
                let mut file = whole.to_vec();
                file[at] = value;
                files.push((format!("{name}-{at}-{value}.chd"), file));
            }
        }
    }
    let files: Vec<_> = files
        .iter()
        .map(|(name, file)| (name.as_str(), &file[..]))
        .collect();
    let (contents, _) = found(&files, BOTH)?;
    assert_eq!(contents.games.len() + contents.refused.len(), files.len());
    Ok(())
}

#[test]
fn a_disc_is_known_in_an_archive_unless_it_is_a_chd_file() -> TestResult {
    let image = psp();
    for (name, bytes, system) in [
        ("disc.iso", &image, Some(SystemId::Psp)),
        ("disc.cso", &cso(&image)?, Some(SystemId::Psp)),
        ("disc.chd", &chd(&image, SECTOR, b"DVD ", ""), None),
    ] {
        assert_system(&[("a.zip", &zip(&[(name, bytes)])?)], system)?;
    }
    Ok(())
}

#[test]
fn a_package_holds_the_disc_of_its_system() -> TestResult {
    let package = |system: &str, name: &str, bytes: &[u8]| {
        let manifest =
            format!("format = 1\ntitle = \"Disc\"\nsystem = \"{system}\"\ngame = \"{name}\"\n");
        zip(&[("hearth.toml", manifest.as_bytes()), (name, bytes)])
    };
    let file = package("psp", "disc.iso", &psp())?;
    assert_system(&[("a.hearth", &file)], Some(SystemId::Psp))?;
    let file = package("psp", "disc.iso", &playstation())?;
    assert_system(&[("a.hearth", &file)], None)?;
    let file = package("ps1", "disc.chd", COMPRESSED[0].1)?;
    assert_system(&[("a.hearth", &file)], Some(SystemId::Ps1))
}

#[test]
fn discs_survive_a_lost_database() -> TestResult {
    let image = psp();
    let files = [
        ("a.iso", image.clone(), "psp"),
        ("b.cso", cso(&image)?, "psp"),
        ("c.chd", COMPRESSED[0].1.to_vec(), "ps1"),
    ];
    let dir = tempfile::tempdir()?;
    let [drive, data, catalog] = ["drive", "data", "catalog"].map(|name| dir.path().join(name));
    for dir in [&drive, &catalog] {
        fs::create_dir(dir)?;
    }
    for (name, bytes, system) in &files {
        fs::write(drive.join(name), bytes)?;
        let sha1: String = Sha1::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect();
        writeln!(
            fs::File::options()
                .create(true)
                .append(true)
                .open(catalog.join(format!("{system}.dat")))?,
            "game (\n\tname \"{name}\"\n\trom ( name \"{name}\" size {} sha1 {sha1} )\n)",
            bytes.len()
        )?;
    }
    let library = open(&data, &catalog)?;
    let contents = library
        .scan(&[drive], BOTH, &Interrupt::new(), |_| {})?
        .ok_or("interrupted")?;
    library.import(&contents.games, Place::Console, &Interrupt::new(), |_| {});
    // Those added within one second have no order of their own.
    let games = |library: &Library| -> hearth_library::Result<Vec<_>> {
        let mut games = library.games()?;
        games.sort_by(|a, b| a.title.cmp(&b.title));
        Ok(games)
    };
    let imported = games(&library)?;
    assert_eq!(imported.len(), files.len());
    let mut dates = Vec::new();
    for game in &imported {
        dates.push(fs::metadata(&game.reachable_files()?.content)?.modified()?);
    }
    dates.dedup();
    assert_eq!(dates.len(), 1, "each file has the date of the import");
    drop(library);
    fs::remove_file(data.join("library/library.sqlite"))?;
    assert_eq!(games(&open(&data, &catalog)?)?, imported);
    Ok(())
}

#[test]
fn a_disc_is_known_whatever_its_file_is_called() -> TestResult {
    let dir = tempfile::tempdir()?;
    let [drive, data, catalog] = ["drive", "data", "catalog"].map(|name| dir.path().join(name));
    fs::create_dir(&drive)?;
    fs::write(drive.join(OsStr::from_bytes(b"\xE9t\xE9.iso")), psp())?;
    let contents = open(&data, &catalog)?
        .scan(&[drive], BOTH, &Interrupt::new(), |_| {})?
        .ok_or("interrupted")?;
    assert_eq!(contents.games.len(), 1);
    Ok(())
}

/// Some tools write the first index with one figure, or end the names of the volume
/// descriptor with zeros.
#[test]
fn a_disc_written_otherwise_is_known() -> TestResult {
    let mut image = playstation();
    image[VOLUME * SECTOR + 8..][..32]
        .copy_from_slice(b"PLAYSTATION\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0");
    let sheet = b"FILE \"disc.bin\" BINARY\n  TRACK 1 MODE2/2352\n    INDEX 1 00:00:00\n";
    assert_system(
        &[("disc.cue", sheet), ("disc.bin", &raw(&image, 2))],
        Some(SystemId::Ps1),
    )
}

/// Each may have to be unpacked far, so a small archive could take hours.
#[test]
fn an_archive_of_endless_discs_is_read_in_part() -> TestResult {
    let image = psp();
    let names: Vec<_> = (0..1_100).map(|n| format!("{n}.iso")).collect();
    let mut entries: Vec<_> = names.iter().map(|name| (&name[..], &image[..])).collect();
    entries.push(("last.sfc", b"game"));
    let file = zip(&entries)?;
    let (contents, _) = found(&[("a.zip", &file)], &[SystemId::Psp, SystemId::Snes])?;
    assert_eq!(contents.games.len(), 1_000 + 1);
    assert_eq!(contents.refused.len(), 1, "the archive, once");
    Ok(())
}

/// What it holds of the disc is only what differs from another file's.
#[test]
fn a_chd_file_that_needs_another_is_not_recognised() -> TestResult {
    const PARENT: usize = 104;
    let mut file = COMPRESSED[0].1.to_vec();
    file[PARENT..][..20].fill(1);
    assert_system(&[("disc.chd", &file)], None)
}

#[test]
fn a_disc_of_a_console_without_an_engine_is_passed_over() -> TestResult {
    let file = chd(&psp(), SECTOR, b"DVD ", "");
    let (contents, _) = found(&[("disc.chd", &file)], &[SystemId::Ps1])?;
    assert!(contents.games.is_empty() && contents.refused.is_empty());
    Ok(())
}
