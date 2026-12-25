//! The list of transfers, against a real database.

use std::fs;
use std::path::Path;

use hearth_games::SystemId;
use hearth_library::{
    Carrier, DISC_READER, Error, GamesDriveId, Hold, ImportEvent, Interrupt, Library, Need, Place,
    Reason, STORAGE_RESERVE, TransferFailure, TransferProgress, TransferRequest,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn open(root: &Path) -> hearth_library::Result<Library> {
    Library::open(
        &root.join("library"),
        &root.join("catalog"),
        Path::new(DISC_READER),
    )
}

/// Bytes free on the console.
fn free(library: &Library) -> Result<u64, Box<dyn std::error::Error>> {
    Ok(library
        .free_space(Place::Console)?
        .ok_or("the console is away")?)
}

fn request(title: &str, room: u64) -> TransferRequest {
    TransferRequest {
        title: title.to_owned(),
        cover: None,
        origin: "A catalogue".to_owned(),
        subject: format!("recipe:{title}"),
        carrier: Carrier::Network,
        resumable: true,
        place: Place::Console,
        size: 1_000,
        room,
    }
}

#[test]
fn a_restart_keeps_the_list_in_the_order_it_was_asked() -> TestResult {
    let dir = tempfile::tempdir()?;
    let library = open(dir.path())?;
    let cover = Some(b"image".to_vec());
    let first = library.add_transfer(
        &TransferRequest {
            cover: cover.clone(),
            ..request("First", 3_000)
        },
        &[],
    )?;
    let first = first.ok_or("no room")?;
    let second = library
        .add_transfer(&request("Second", 2_000), &[])?
        .ok_or("no room")?;
    assert_eq!((first.progress.to_write, first.hold), (3_000, None));
    let progress = TransferProgress {
        received: 400,
        to_write: 2_600,
    };
    let needs = Some(Hold::Needs(Need::Drive));
    assert!(library.record_transfer(first.id, Carrier::Drive, needs)?);
    assert!(library.record_progress(first.id, progress)?);
    drop(library);

    let library = open(dir.path())?;
    let kept = library.transfers()?;
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].id, first.id);
    assert_eq!(kept[0].carrier, Carrier::Drive);
    assert_eq!((kept[0].progress, kept[0].hold), (progress, needs));
    assert_eq!(kept[1], second);
    assert_eq!(library.transfer_cover(first.id)?, cover);
    assert_eq!(library.transfer_cover(second.id)?, None);
    Ok(())
}

#[test]
fn a_removed_transfer_never_gives_its_id_to_another() -> TestResult {
    let dir = tempfile::tempdir()?;
    let library = open(dir.path())?;
    let removed = library
        .add_transfer(&request("One", 0), &[])?
        .ok_or("no room")?;
    assert!(library.remove_transfer(removed.id)?);
    assert!(!library.remove_transfer(removed.id)?);
    assert!(!library.record_transfer(
        removed.id,
        removed.carrier,
        Some(Hold::Failed(TransferFailure::DamagedFile)),
    )?);
    assert!(!library.record_progress(removed.id, removed.progress)?);
    drop(library);
    let library = open(dir.path())?;
    let next = library
        .add_transfer(&request("Two", 0), &[])?
        .ok_or("no room")?;
    assert_ne!(next.id, removed.id);
    Ok(())
}

#[test]
fn a_transfer_is_accepted_only_with_room_for_every_other() -> TestResult {
    let dir = tempfile::tempdir()?;
    let library = open(dir.path())?;
    // Other programs write to this disk meanwhile: the half left over covers it.
    let half = (free(&library)? - STORAGE_RESERVE) / 2;
    let most = library
        .add_transfer(&request("Most of it", half + half / 2), &[])?
        .ok_or("no room")?;
    assert_eq!(library.add_transfer(&request("As much", half), &[])?, None);
    let written = TransferProgress {
        received: 1_000,
        to_write: 0,
    };
    library.record_progress(most.id, written)?;
    assert!(
        library
            .add_transfer(&request("As much", half), &[])?
            .is_some()
    );
    assert_eq!(library.transfers()?.len(), 2);
    Ok(())
}

#[test]
fn a_transfer_to_a_drive_takes_no_room_of_the_console() -> TestResult {
    let dir = tempfile::tempdir()?;
    let library = open(dir.path())?;
    let path = dir.path().join("drive");
    fs::create_dir(&path)?;
    let id = GamesDriveId::from_bytes([7; 16]);
    let place = Place::Drive(id);
    let on_drive = TransferRequest {
        place,
        ..request("Most of it", free(&library)? / 4 * 3)
    };
    assert!(matches!(
        library.add_transfer(&on_drive, &[]),
        Err(Error::DriveAway)
    ));
    library.add_drive(&id, &fs::File::open(&path)?, "Fast", 1_000)?;
    assert!(library.connect_drive(&id, &path, fs::File::open(&path)?)?);
    let added = library.add_transfer(&on_drive, &[])?.ok_or("no room")?;
    assert_eq!(
        (added.place, library.transfers()?),
        (place, vec![added.clone()])
    );
    assert_eq!(library.add_transfer(&on_drive, &[])?, None);
    let here = request("As much here", on_drive.room);
    assert!(library.add_transfer(&here, &[])?.is_some());
    Ok(())
}

#[test]
fn a_transfer_takes_the_room_of_those_it_replaces() -> TestResult {
    let dir = tempfile::tempdir()?;
    let library = open(dir.path())?;
    let most = (free(&library)? - STORAGE_RESERVE) / 4 * 3;
    let request = request("Most of it", most);
    let first = library.add_transfer(&request, &[])?.ok_or("no room")?;
    assert_eq!(library.add_transfer(&request, &[])?, None);
    let second = library
        .add_transfer(&request, &[first.id])?
        .ok_or("no room")?;
    let replaced = second.id;
    let kept = library.transfers()?;
    assert_eq!(kept, [second]);

    let too_large = TransferRequest {
        room: u64::MAX,
        ..request
    };
    assert_eq!(library.add_transfer(&too_large, &[replaced])?, None);
    assert_eq!(library.transfers()?, kept, "it stays");
    Ok(())
}

#[test]
fn an_import_leaves_the_transfers_their_room() -> TestResult {
    let dir = tempfile::tempdir()?;
    let library = open(dir.path())?;
    let drive = dir.path().join("drive");
    fs::create_dir(&drive)?;
    // Sparse, and larger than what other programs write to this disk meanwhile.
    let before = free(&library)?;
    let game = fs::File::create(drive.join("game.gba"))?;
    game.set_len(before / 4)?;
    let most = before - STORAGE_RESERVE - before / 8;
    library
        .add_transfer(&request("Most of it", most), &[])?
        .ok_or("no room")?;
    assert!(free(&library)? < before / 4);

    let interrupt = Interrupt::new();
    let found = library
        .scan(&[drive], &[SystemId::Gba], &interrupt, |_| {})?
        .ok_or("interrupted")?;
    let report = library.import(&found.games, Place::Console, &interrupt, |_| {});
    let reasons: Vec<_> = report.not_imported.iter().map(|game| game.reason).collect();
    assert_eq!(reasons, [Reason::NotEnoughSpace]);
    Ok(())
}

#[test]
fn a_transfer_leaves_a_running_import_its_room() -> TestResult {
    let dir = tempfile::tempdir()?;
    let library = open(dir.path())?;
    let drive = dir.path().join("drive");
    fs::create_dir(&drive)?;
    // Sparse, and larger than what other programs write to this disk meanwhile.
    let before = free(&library)?;
    fs::File::create(drive.join("game.gba"))?.set_len(before / 4)?;
    let interrupt = Interrupt::new();
    let found = library
        .scan(&[drive], &[SystemId::Gba], &interrupt, |_| {})?
        .ok_or("interrupted")?;
    let mut during = None;
    library.import(&found.games, Place::Console, &interrupt, |event| {
        if matches!(event, ImportEvent::Copying { .. }) {
            during = free(&library).ok();
            interrupt.stop();
        }
    });
    assert!(during.ok_or("nothing was copied")? < before - before / 8);
    Ok(())
}

#[test]
fn an_import_to_a_drive_that_is_away_leaves_its_room() -> TestResult {
    let dir = tempfile::tempdir()?;
    let library = open(dir.path())?;
    let (drive, root) = (dir.path().join("drive"), dir.path().join("games-drive"));
    fs::create_dir(&drive)?;
    fs::create_dir(&root)?;
    let id = GamesDriveId::from_bytes([7; 16]);
    let place = Place::Drive(id);
    library.add_drive(&id, &fs::File::open(&root)?, "Fast", 1_000)?;
    let size = free(&library)? / 2;
    fs::File::create(drive.join("game.gba"))?.set_len(size)?;
    let interrupt = Interrupt::new();
    let found = library
        .scan(&[drive], &[SystemId::Gba], &interrupt, |_| {})?
        .ok_or("interrupted")?;
    library.import(&found.games, place, &interrupt, |_| {});
    library.connect_drive(&id, &root, fs::File::open(&root)?)?;
    let left = library.free_space(place)?.ok_or("the drive is away")?;
    assert!(left > size);
    Ok(())
}
