//! Packages made of the games that players have.

use std::fs;
use std::path::Path;

use hearth_prepare::{GameId, Interrupt, Order, PackError, Packer, PatchError, SystemId, Verified};
use sha1::Sha1;
use sha2::{Digest as _, Sha256};

use crate::player::discs::{playstation, zip};
use crate::player::programs::program;
use crate::player::{DISC_READER, PNG, Player, TestResult, chd, cue, plain};

fn id(files: &[&[u8]]) -> GameId {
    GameId::of_files(
        files
            .iter()
            .map(|file| Sha256::digest(file).into())
            .collect(),
    )
}

#[test]
fn a_cartridge_becomes_a_package_with_the_title_of_the_catalog_and_its_cover() -> TestResult {
    let player = Player::with(&[("quest_v2.sfc", b"cartridge"), ("quest_v2.png", PNG)])?;
    let sha1: String = Sha1::digest(b"cartridge")
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect();
    let catalog = format!(
        "game (\n\tname \"Star Quest, The (USA)\"\n\trom ( name \"a.sfc\" size 9 sha1 {sha1} )\n)\n"
    );
    player.put("catalog/snes.dat", catalog.as_bytes())?;

    let packed = player.pack_all()?;
    assert_eq!(packed.title, "The Star Quest");
    assert_eq!(packed.id, id(&[b"cartridge"]));
    assert_eq!(player.packages()?, ["The Star Quest.hearth"]);
    let game = player.game("packages")?;
    assert_eq!(game.system(), SystemId::Snes);
    assert_eq!(game.read_cover().as_deref(), Some(PNG));
    Ok(())
}

#[test]
fn the_player_chooses_the_title_and_any_image_as_the_cover() -> TestResult {
    let player = Player::with(&[("a.gba", b"cartridge"), ("a.png", PNG)])?;
    let mut image = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(20, 30).write_to(&mut image, image::ImageFormat::WebP)?;
    let cover = player.put("cover.webp", &image.into_inner())?;
    let packed = player.pack(Order {
        title: Some("  Quest: \u{202e}Two "),
        cover: Some(&cover),
        ..plain(&player.game("games")?)
    })?;
    assert_eq!(packed.title, "Quest: Two");
    assert_eq!(player.packages()?, ["Quest Two.hearth"]);
    let made = player.game("packages")?.read_cover().ok_or("no cover")?;
    assert_eq!(image::load_from_memory(&made)?.height(), 30);
    Ok(())
}

#[test]
fn an_image_that_cannot_be_a_cover_costs_the_game_only_when_it_was_chosen() -> TestResult {
    let player = Player::with(&[("a.gba", b"cartridge"), ("a.png", b"no image")])?;
    let game = player.game("games")?;
    let cover = player.at("games/a.png");
    let refused = player.pack(Order {
        cover: Some(&cover),
        ..plain(&game)
    });
    assert!(matches!(refused, Err(PackError::Cover(_))), "{refused:?}");
    player.pack(plain(&game))?;
    assert!(!player.game("packages")?.has_cover());
    Ok(())
}

#[test]
fn a_disc_goes_with_all_its_files() -> TestResult {
    let track = playstation();
    let player = Player::with(&[
        ("Game.cue", &cue("Track.bin")),
        ("Track.bin", &track),
        ("game.sbi", b"side file"),
    ])?;
    let packed = player.pack(plain(&player.game("games/Game.cue")?))?;
    assert_eq!(packed.id, id(&[&track]));
    let game = player.game("packages")?;
    assert_eq!(game.system(), SystemId::Ps1);
    assert_eq!(game.files.len(), 3);
    Ok(())
}

#[test]
fn numbered_discs_make_one_package() -> TestResult {
    let (one, two) = (chd(1), chd(2));
    let player = Player::with(&[("Epic (Disc 1).chd", &one), ("Epic (Disc 2).chd", &two)])?;
    let packed = player.pack_all()?;
    assert_eq!(packed.title, "Epic");
    assert_eq!(packed.id, id(&[&one, &two]));
    let paths: Vec<_> = player
        .game("packages")?
        .files
        .iter()
        .map(|file| file.path.clone())
        .collect();
    assert_eq!(
        paths,
        ["game.m3u", "Epic (Disc 1).chd", "Epic (Disc 2).chd"]
    );
    Ok(())
}

#[test]
fn a_windows_game_is_packed_whole_from_its_own_folder() -> TestResult {
    let start = program(300);
    let player = Player::with(&[
        ("Star Quest/Binaries/Win64/StarQuest.exe", &start),
        ("Star Quest/Data/Levels.pak", b"levels"),
        ("Star Quest/Thumbs.db", b"litter"),
    ])?;
    let packed = player.pack(plain(&player.game("games/Star Quest")?))?;
    assert_eq!(packed.title, "Star Quest");
    assert_eq!(packed.id, id(&[&start, b"levels"]));
    let game = player.game("packages")?;
    assert_eq!(game.system(), SystemId::Pc);
    let paths: Vec<_> = game.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["Binaries/Win64/StarQuest.exe", "Data/Levels.pak"]);
    Ok(())
}

#[test]
fn a_game_in_an_archive_or_in_a_package_is_packed_again() -> TestResult {
    let archive = zip(&[("Quest.gba", b"cartridge"), ("Quest.png", PNG)])?;
    let player = Player::with(&[("games.zip", &archive)])?;
    let first = player.pack_all()?;
    let packed = player.pack(Order {
        title: Some("Another"),
        ..plain(&player.game_at(&first.path)?)
    })?;
    assert_eq!(packed.id, id(&[b"cartridge"]));
    let game = player.game_at(&packed.path)?;
    assert_eq!(game.title(), "Another");
    assert!(game.has_cover());
    Ok(())
}

#[test]
fn the_same_game_makes_the_same_package() -> TestResult {
    let data = vec![7; 3_000_000];
    let packages: Vec<_> = (0..2)
        .map(|_| {
            Ok(fs::read(
                Player::with(&[("Quest.nds", &data)])?.pack_all()?.path,
            )?)
        })
        .collect::<TestResult<_>>()?;
    assert_eq!(packages[0], packages[1]);
    assert!(packages[0].len() < 100_000, "compressed");
    Ok(())
}

#[test]
fn games_with_one_title_get_a_package_each() -> TestResult {
    let player = Player::with(&[
        ("Tetris.gb", b"one"),
        ("Tetris.nes", b"two"),
        ("More/tetris.gb", b"three"),
        ("More/Tetris (Copy).gb", b"one"),
    ])?;
    for replaces in [false, true] {
        let made = player.pack_each(replaces)?;
        assert_eq!(made.iter().filter(|made| made.is_ok()).count(), 3);
        let is_same = |made: &&Result<_, _>| matches!(made, Err(PackError::SameGame(_)));
        assert_eq!(made.iter().filter(is_same).count(), 1);
        assert_eq!(player.packages()?.len(), 3);
    }
    Ok(())
}

/// Changes the first byte of a game to `Z`.
const IPS: &[u8] = b"PATCH\0\0\0\0\x01ZEOF";

#[test]
fn a_patch_goes_on_a_cartridge_wherever_it_is_and_leaves_it_as_it_was() -> TestResult {
    for (name, bytes) in [
        ("Quest.gba", b"cartridge".to_vec()),
        ("Quest.zip", zip(&[("Quest.gba", b"cartridge")])?),
    ] {
        let player = Player::with(&[(name, &bytes)])?;
        let patch = player.put("translation.ips", IPS)?;
        let packed = player.pack(Order {
            patch: Some(&patch),
            ..plain(&player.game("games")?)
        })?;
        assert_eq!(packed.patched, Some(Verified::No));
        assert_eq!(packed.id, id(&[b"Zartridge"]));
        assert_eq!(packed.title, "Quest");
        assert_eq!(fs::read(player.at("games").join(name))?, bytes);
    }
    Ok(())
}

#[test]
fn a_patch_goes_on_the_first_track_of_a_disc() -> TestResult {
    let mut track = playstation();
    let player = Player::with(&[("Game.cue", &cue("Track.bin")), ("Track.bin", &track)])?;
    let patch = player.put("translation.ips", IPS)?;
    let packed = player.pack(Order {
        patch: Some(&patch),
        ..plain(&player.game("games")?)
    })?;
    track[0] = b'Z';
    assert_eq!(packed.id, id(&[&track]));
    Ok(())
}

#[test]
fn a_patch_that_cannot_go_on_a_game_makes_no_package() -> TestResult {
    let player = Player::with(&[
        ("Epic/Epic (Disc 1).chd", &chd(1)),
        ("Epic/Epic (Disc 2).chd", &chd(2)),
        ("Quest/Quest.exe", &program(300)),
        ("Quest.gba", b"cartridge"),
    ])?;
    let patch = player.put("translation.ips", IPS)?;
    for game in ["games/Epic", "games/Quest"] {
        let refused = player.pack(Order {
            patch: Some(&patch),
            ..plain(&player.game(game)?)
        });
        assert!(matches!(refused, Err(PackError::NotPatchable)), "{game}");
    }
    let text = player.put("readme.txt", b"a text")?;
    let refused = player.pack(Order {
        patch: Some(&text),
        ..plain(&player.game("games/Quest.gba")?)
    });
    let unknown = PatchError::UnknownFormat.to_string();
    assert_eq!(refused.err().map(|error| error.to_string()), Some(unknown));
    assert_eq!(player.packages()?, [""; 0]);
    Ok(())
}

#[test]
fn a_patch_does_not_go_on_a_compressed_disc() -> TestResult {
    let player = Player::with(&[("Epic.chd", &chd(1))])?;
    let patch = player.put("translation.ips", IPS)?;
    let refused = player.pack(Order {
        patch: Some(&patch),
        ..plain(&player.game("games")?)
    });
    assert!(matches!(refused, Err(PackError::CompressedDisc)));
    Ok(())
}

#[test]
fn a_package_that_is_there_stays_unless_the_player_replaces_it() -> TestResult {
    let player = Player::with(&[("Quest.gba", b"cartridge")])?;
    let first = player.pack_all()?;
    fs::write(&first.path, b"the player's")?;
    let game = player.game("games")?;
    let refused = player.pack(plain(&game));
    assert!(matches!(refused, Err(PackError::AlreadyThere(_))));
    assert_eq!(fs::read(&first.path)?, b"the player's");
    player
        .packer(true)
        .pack(plain(&game), &Interrupt::new(), &mut |_, _| {})?;
    assert_eq!(player.game("packages")?.title(), "Quest");
    assert_eq!(player.packages()?, ["Quest.hearth"]);
    Ok(())
}

#[test]
fn a_package_can_take_its_own_place() -> TestResult {
    let player = Player::with(&[("Quest.gba", b"cartridge")])?;
    let first = player.pack_all()?;
    let cover = player.put("cover.png", PNG)?;
    let again = player.packer(true).pack(
        Order {
            cover: Some(&cover),
            ..plain(&player.game_at(&first.path)?)
        },
        &Interrupt::new(),
        &mut |_, _| {},
    )?;
    assert_eq!(again.path, first.path);
    assert!(player.game("packages")?.has_cover());
    Ok(())
}

#[test]
fn a_package_never_goes_in_the_folder_of_its_game() -> TestResult {
    let player = Player::with(&[("Quest/Quest.exe", &program(300))])?;
    let game = player.game("games/Quest")?;
    let output = player.at("games/Quest/new/packages");
    let mut packer = Packer::new(
        &output,
        Path::new(DISC_READER),
        &player.at("catalog"),
        false,
    );
    let refused = packer.pack(plain(&game), &Interrupt::new(), &mut |_, _| {});
    assert!(matches!(refused, Err(PackError::OutputInGame)));
    assert!(!player.at("games/Quest/new").exists());
    Ok(())
}

#[test]
fn stopping_or_losing_the_game_leaves_nothing() -> TestResult {
    let player = Player::with(&[("Quest.gba", &[1; 2_000_000])])?;
    let game = player.game("games")?;
    let interrupt = Interrupt::new();
    let mut packer = player.packer(false);
    // Once the package is written, while it is read back.
    let stopped = packer.pack(plain(&game), &interrupt, &mut |done, total| {
        if done > total / 2 {
            interrupt.stop();
        }
    });
    assert!(matches!(stopped, Err(PackError::Stopped)));
    assert_eq!(player.packages()?, [""; 0]);

    fs::remove_file(player.at("games/Quest.gba"))?;
    let gone = player.pack(plain(&game));
    assert!(matches!(gone, Err(PackError::Game(_))), "{gone:?}");
    assert_eq!(player.packages()?, [""; 0]);
    Ok(())
}
