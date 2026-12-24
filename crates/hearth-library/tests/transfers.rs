//! The list of transfers, against a real database.

use std::path::Path;

use hearth_library::{
    Carrier, DISC_READER, Hold, Library, Need, STORAGE_RESERVE, TransferFailure, TransferProgress,
    TransferRequest,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn open(root: &Path) -> hearth_library::Result<Library> {
    Library::open(
        &root.join("library"),
        &root.join("catalog"),
        Path::new(DISC_READER),
    )
}

fn request(title: &str, room: u64) -> TransferRequest {
    TransferRequest {
        title: title.to_owned(),
        cover: None,
        origin: "A catalogue".to_owned(),
        subject: format!("recipe:{title}"),
        carrier: Carrier::Network,
        resumable: true,
        size: 1_000,
        room,
    }
}

#[test]
fn a_restart_keeps_the_list_in_the_order_it_was_asked() -> TestResult {
    let dir = tempfile::tempdir()?;
    let library = open(dir.path())?;
    let cover = Some(b"image".to_vec());
    let first = library.add_transfer(&TransferRequest {
        cover: cover.clone(),
        ..request("First", 3_000)
    })?;
    let first = first.ok_or("no room")?;
    let second = library
        .add_transfer(&request("Second", 2_000))?
        .ok_or("no room")?;
    assert_eq!((first.progress.to_write, first.hold), (3_000, None));
    let progress = TransferProgress {
        received: 400,
        to_write: 2_600,
    };
    let needs = Some(Hold::Needs(Need::Drive));
    assert!(library.record_transfer(first.id, Carrier::Drive, progress, needs)?);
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
    let removed = library.add_transfer(&request("One", 0))?.ok_or("no room")?;
    assert!(library.remove_transfer(removed.id)?);
    assert!(!library.remove_transfer(removed.id)?);
    assert!(!library.record_transfer(
        removed.id,
        removed.carrier,
        removed.progress,
        Some(Hold::Failed(TransferFailure::DamagedFile)),
    )?);
    drop(library);
    let library = open(dir.path())?;
    let next = library.add_transfer(&request("Two", 0))?.ok_or("no room")?;
    assert_ne!(next.id, removed.id);
    Ok(())
}

#[test]
fn a_transfer_is_accepted_only_with_room_for_every_other() -> TestResult {
    let dir = tempfile::tempdir()?;
    let library = open(dir.path())?;
    // Other programs write to this disk meanwhile: the half left over covers it.
    let half = (library.free_space()? - STORAGE_RESERVE) / 2;
    let most = library
        .add_transfer(&request("Most of it", half + half / 2))?
        .ok_or("no room")?;
    assert_eq!(library.add_transfer(&request("As much", half))?, None);
    let written = TransferProgress {
        received: 1_000,
        to_write: 0,
    };
    library.record_transfer(most.id, most.carrier, written, None)?;
    assert!(library.add_transfer(&request("As much", half))?.is_some());
    assert_eq!(library.transfers()?.len(), 2);
    Ok(())
}
