//! Level 2 scenarios: the real engine and its layers, with shell scripts in
//! place of Proton and of the games (`proton.sh`, `wineserver.sh`).
//!
//! They need user namespaces without privileges, and a user other than root:
//! root keeps its privileges in the programs it starts.

mod compositor;
mod harness;

use std::fs;
use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
use std::path::Path;
use std::process::Command;

use hearth_test_unit::{kill, wait_for};

use crate::harness::{Console, Game};

type TestResult = anyhow::Result<()>;

/// Runs until it is told to end.
const FOREVER: &str = "echo $$ > started; while :; do sleep 0.02; done";

/// Starts a game that runs until it is told to end, and waits until it runs.
fn play_forever(console: &mut Console) -> anyhow::Result<Game> {
    let mut game = console.play("ann", FOREVER)?;
    game.ready()?;
    wait_for(&console.path("saves/ann/game/bin/started"))?;
    Ok(game)
}

#[test]
fn what_a_game_writes_goes_to_its_player_and_the_system_s_part_to_nobody() -> TestResult {
    let mut console = Console::new()?;
    let script = r#"
        echo progress > "$prefix/drive_c/users/save"
        echo settings > settings.ini
        echo temporary > "$prefix/drive_c/windows/temporary"
        rm "$prefix/system.reg"
    "#;
    assert_eq!(console.play("ann", script)?.status()?, 0);

    let saves = console.path("saves/ann");
    assert_eq!(
        fs::read_to_string(saves.join("environment/drive_c/users/save"))?,
        "progress\n"
    );
    assert_eq!(
        fs::read_to_string(saves.join("game/bin/settings.ini"))?,
        "settings\n"
    );
    assert!(!saves.join("environment/drive_c/windows").exists());
    assert_eq!(fs::read_dir(console.path("content/bin"))?.count(), 1);
    // Only the two layers are left: a work directory would keep the library
    // from deleting the save.
    assert_eq!(fs::read_dir(&saves)?.count(), 2);
    fs::remove_dir_all(&saves)?;
    assert_eq!(fs::read_dir(console.path("cache/running"))?.count(), 0);
    Ok(())
}

#[test]
fn a_player_finds_their_files_again_and_not_those_of_another() -> TestResult {
    let mut console = Console::new()?;
    console
        .play(
            "ann",
            r#"echo ann > "$prefix/drive_c/users/name"; echo ann > name"#,
        )?
        .wait()?;
    let read = r#"cat "$prefix/drive_c/users/name" name > "$prefix/drive_c/users/read" 2>&1"#;
    console.play("ann", read)?.wait()?;
    assert_eq!(
        fs::read_to_string(console.path("saves/ann/environment/drive_c/users/read"))?,
        "ann\nann\n"
    );
    let look = r#"[ ! -e "$prefix/drive_c/users/name" ] && [ ! -e name ]; echo $? > alone"#;
    console.play("bob", look)?.wait()?;
    assert_eq!(
        fs::read_to_string(console.path("saves/bob/game/bin/alone"))?,
        "0\n"
    );
    Ok(())
}

#[test]
fn the_layers_and_the_engine_s_files_are_out_of_the_game_s_reach() -> TestResult {
    let mut console = Console::new()?;
    let (saves, cache) = (console.path("saves/ann"), console.path("cache"));
    // The engine keeps both directories open.
    let script = format!(
        r#"
        ls -A "{saves}" "{cache}" > seen
        for file in /proc/$PPID/root /proc/$PPID/fd/*; do
            ls "$file/" 2> /dev/null >> seen && echo "$file" >> seen
        done
        umount "{cache}" 2> /dev/null && echo unmounted >> seen
        : "#,
        saves = saves.display(),
        cache = cache.display()
    );
    assert_eq!(console.play("ann", &script)?.status()?, 0);
    assert_eq!(
        fs::read_to_string(saves.join("game/bin/seen"))?,
        format!("{}:\n\n{}:\n", cache.display(), saves.display())
    );
    Ok(())
}

#[test]
fn the_environment_is_prepared_once_for_each_version_of_proton() -> TestResult {
    let mut console = Console::new()?;
    console.play("ann", "")?.wait()?;
    console.play("bob", "")?.wait()?;
    assert_eq!(console.log().matches("prepared").count(), 1);

    console.set_proton_version("2 proton-two")?;
    console.play("ann", "")?.wait()?;
    assert_eq!(console.log().matches("prepared").count(), 2);
    let environments = fs::read_dir(console.path("cache/environments"))?
        .map(|entry| Ok(entry?.file_name()))
        .collect::<std::io::Result<Vec<_>>>()?;
    assert_eq!(environments, ["2-proton-two-1"]);
    let registry = console.path("cache/environments/2-proton-two-1/pfx/system.reg");
    assert!(fs::read_to_string(registry)?.contains("report-crash"));
    Ok(())
}

#[test]
fn an_interrupted_preparation_is_started_again() -> TestResult {
    for (signal, status) in [("TERM", Some(0)), ("KILL", None)] {
        let mut console = Console::new()?;
        console.hold_preparation(true)?;
        let mut game = console.play("ann", "")?;
        wait_for(&console.path("log"))?;
        assert!(
            game.control().is_err(),
            "a client sees an engine without a game"
        );
        game.signal(signal)?;
        assert_eq!(game.wait()?.code(), status);
        assert!(!console.path("cache/environments").exists());

        console.hold_preparation(false)?;
        assert_eq!(console.play("ann", "")?.status()?, 0);
        assert_eq!(console.log().matches("prepared").count(), 2);
    }
    Ok(())
}

#[test]
fn a_killed_engine_leaves_nothing_in_the_way_of_the_next() -> TestResult {
    let mut console = Console::new()?;
    let mut game = play_forever(&mut console)?;
    game.signal("KILL")?;
    game.wait()?;
    // The unit's PID namespace would end it with the engine.
    let program = fs::read_to_string(console.path("saves/ann/game/bin/started"))?;
    kill("KILL", program.trim())?;
    assert!(console.path("saves/ann/game.work").exists());

    assert_eq!(console.play("ann", "cat started > again")?.status()?, 0);
    assert_eq!(
        fs::read_to_string(console.path("saves/ann/game/bin/again"))?,
        program
    );
    assert!(!console.path("saves/ann/game.work").exists());
    assert_eq!(fs::read_dir(console.path("cache/running"))?.count(), 0);
    Ok(())
}

#[test]
fn the_game_ends_with_its_last_program() -> TestResult {
    let mut console = Console::new()?;
    let launcher = r#"
        (sleep 0.5; echo done > child) &
        echo $! >> "$SERVER/programs"
        exit 5
    "#;
    assert_eq!(console.play("ann", launcher)?.status()?, 0);
    assert!(console.path("saves/ann/game/bin/child").exists());
    Ok(())
}

#[test]
fn a_crash_is_what_the_debugger_reports_whatever_the_status() -> TestResult {
    let mut console = Console::new()?;
    let engine = env!("CARGO_BIN_EXE_hearth-pc");
    let crash = format!("{engine} report-crash 32 152; exit 0");
    assert_eq!(console.play("ann", &crash)?.status()?, 3);
    // The server is gone by the time the engine sees the program's status.
    let quit = r#"rm "$SERVER/socket"; exit 3"#;
    assert_eq!(console.play("ann", quit)?.status()?, 0);
    Ok(())
}

#[test]
fn a_game_that_proton_cannot_start_is_a_failure() -> TestResult {
    let mut console = Console::new()?;
    console.play("ann", "")?.wait()?;
    console.break_proton()?;
    assert_eq!(console.play("ann", "")?.status()?, 1);
    Ok(())
}

#[test]
fn a_file_that_is_no_windows_program_is_unreadable_content() -> TestResult {
    let mut console = Console::new()?;
    fs::write(console.path("content/bin/game.exe"), "#!/bin/sh\n")?;
    assert_eq!(console.start("ann")?.status()?, 2);
    fs::remove_file(console.path("content/bin/game.exe"))?;
    assert_eq!(console.start("ann")?.status()?, 2);
    Ok(())
}

#[test]
fn sigterm_ends_every_program_and_exits_normally() -> TestResult {
    let mut console = Console::new()?;
    let mut game = play_forever(&mut console)?;
    game.signal("TERM")?;
    assert_eq!(game.status()?, 0);
    assert!(console.log().contains("wineserver -k"));
    assert!(!console.path("saves/ann/game.work").exists());
    Ok(())
}

#[test]
fn losing_the_compositor_ends_the_game_with_status_6() -> TestResult {
    let mut console = Console::new()?;
    let mut game = play_forever(&mut console)?;
    game.lose_compositor()?;
    assert_eq!(game.status()?, 6);
    assert!(console.log().contains("wineserver -k"));
    Ok(())
}

/// The manifest's need leaves a GPU of ten teraflops room for 1080 lines.
#[test]
fn a_game_is_offered_a_display_that_suits_the_machine() -> TestResult {
    for (gpu_power, height) in [("unknown", 720), ("10000", 1080)] {
        let mut console = Console::new()?;
        console.gpu_power = gpu_power;
        let mut game = console.play("ann", "")?;
        assert_eq!(game.status()?, 0);
        assert_eq!(game.compositor()?.offered(), height);
        // The engine still reaches what it remembers while the game does not.
        for file in fs::read_dir(console.path("cache/levels"))? {
            assert!(fs::read_to_string(file?.path())?.contains("untried = false"));
        }
    }
    Ok(())
}

#[test]
fn proton_draws_with_opengl_only_where_no_driver_offers_vulkan() -> TestResult {
    let mut console = Console::new()?;
    for (vulkan, opengl) in [("true", ""), ("unknown", ""), ("false", "1")] {
        console.vulkan = vulkan;
        let mut game = console.play("ann", "echo \"${PROTON_USE_WINED3D-}\" > drawn")?;
        assert_eq!(game.status()?, 0);
        let drawn = fs::read_to_string(console.path("saves/ann/game/bin/drawn"))?;
        assert_eq!(drawn.trim(), opengl, "{vulkan}");
    }
    Ok(())
}

#[test]
fn a_pause_answers_and_the_game_goes_on_after_it() -> TestResult {
    let mut console = Console::new()?;
    let mut game = play_forever(&mut console)?;
    let control = game.control()?;
    zbus::block_on(async {
        assert_eq!(control.state().await?, "running");
        control.pause().await?;
        assert_eq!(control.state().await?, "paused");
        assert_eq!(control.save_error().await?, "");
        control.resume().await?;
        assert_eq!(control.state().await?, "running");
        zbus::Result::Ok(())
    })?;
    game.signal("TERM")?;
    assert_eq!(game.status()?, 0);
    Ok(())
}

/// What the installer of Quest adds to the player's registry.
const QUEST_KEY: &str = r#"
[Software\\Quest]
"Language"="fr"
"Version"="1.0"
"#;

/// Installs a game whose program is the shell script `game`.
fn install_quest(console: &mut Console, game: &str) -> anyhow::Result<()> {
    let installer = format!(
        r#"
        mkdir -p "$prefix/drive_c/Games/Quest"
        printf 'MZ=\n%s' '{game}' > "$prefix/drive_c/Games/Quest/quest.exe"
        echo installed > "$prefix/drive_c/windows/runtime.dll"
        printf %s '{QUEST_KEY}' >> "$prefix/user.reg"
        "#
    );
    assert_eq!(console.install("inno", &installer)?, Some(0));
    Ok(())
}

#[test]
fn what_an_installer_writes_is_one_layer_and_nothing_else() -> TestResult {
    let mut console = Console::new()?;
    install_quest(&mut console, "")?;
    let staging = console.path("staging");
    assert!(fs::read_to_string(staging.join("setup/user.reg"))?.ends_with(QUEST_KEY));
    assert!(
        staging
            .join("setup/drive_c/Games/Quest/quest.exe")
            .is_file()
    );
    // What Proton put in the environment stays there.
    assert!(!staging.join("setup/system.reg").exists());
    assert_eq!(names_in(&staging)?, ["programs.toml", "setup"]);
    assert_eq!(fs::read_dir(console.path("cache/running"))?.count(), 0);
    let environments = fs::read_dir(console.path("cache/environments"))?;
    for environment in environments {
        let registry = fs::read_to_string(environment?.path().join("pfx/user.reg"))?;
        assert!(!registry.contains("Quest"));
    }
    Ok(())
}

#[test]
fn an_installer_runs_silently_and_without_a_display() -> TestResult {
    let mut console = Console::new()?;
    assert_eq!(console.install("msi", "")?, Some(0));
    let installer = console.path("drive/setup quest.exe");
    let installer = installer.to_str().unwrap_or_default().replace('/', r"\");
    assert_eq!(
        console.log(),
        format!(
            r"prepared
wineserver -w
reg add HKCU\Software\Wine\Drivers /v Graphics /f /d null
wineserver -k
wineserver -w
msiexec /i Z:{installer} /qn /norestart
wineserver -k
wineserver -w
reg delete HKCU\Software\Wine\Drivers /v Graphics /f
wineserver -k
wineserver -w
"
        )
    );
    Ok(())
}

#[test]
fn an_installer_with_a_display_is_left_to_the_player() -> TestResult {
    let mut console = Console::new()?;
    assert_eq!(console.install_on(Some("wayland-7"), "inno", "")?, Some(0));
    let installer = console.path("drive/setup quest.exe");
    let installer = installer.to_str().unwrap_or_default().replace('/', r"\");
    assert_eq!(
        console.log(),
        format!(
            r"prepared
wineserver -w
reg query HKCU
wineserver -k
wineserver -w
on wayland-7: Z:{installer} /NORESTART /SP-
wineserver -k
wineserver -w
"
        )
    );
    Ok(())
}

#[test]
fn an_installer_that_fails_is_told_from_one_that_asks_for_a_restart() -> TestResult {
    // 3010, as Linux gives it.
    let restart = "exit 194";
    let mut console = Console::new()?;
    assert_eq!(console.install("msi", restart)?, Some(0));
    fs::remove_dir_all(console.path("staging"))?;
    assert_eq!(console.install("nsis", restart)?, Some(3));
    Ok(())
}

#[test]
fn an_installed_game_runs_where_its_installer_put_it() -> TestResult {
    let mut console = Console::new()?;
    install_quest(
        &mut console,
        r#"grep 1.0 "$prefix/user.reg" > seen; cat ../../windows/runtime.dll ../../windows/library.dll >> seen; echo changed > "$prefix/user.reg""#,
    )?;
    let program = "drive_c/Games/Quest/quest.exe";
    assert_eq!(console.start_installed(program, "ann")?.status()?, 0);

    let environment = console.path("saves/ann/environment");
    assert_eq!(
        fs::read_to_string(environment.join("drive_c/Games/Quest/seen"))?,
        "\"Version\"=\"1.0\"\ninstalled\nlibrary\n"
    );
    assert_eq!(
        fs::read_to_string(environment.join("user.reg"))?,
        "changed\n"
    );
    assert!(fs::read_to_string(console.path("staging/setup/user.reg"))?.ends_with(QUEST_KEY));
    assert_eq!(
        names_in(&console.path("saves/ann"))?,
        ["environment", "registry.toml"]
    );

    // Another player starts from what the installer wrote.
    assert_eq!(console.start_installed(program, "bob")?.status()?, 0);
    let seen = console.path("saves/bob/environment/drive_c/Games/Quest/seen");
    assert!(fs::read_to_string(seen)?.starts_with("\"Version\""));
    Ok(())
}

/// The names of what is in a directory, sorted.
fn names_in(directory: &Path) -> std::io::Result<Vec<String>> {
    let mut names = fs::read_dir(directory)?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<std::io::Result<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

/// An installer that takes Quest to version 2.0.
const PATCH: &str = r#"
    cd "$prefix/drive_c/Games/Quest"
    grep -q '"Version"="1.0"' "$prefix/user.reg" || exit 1
    echo two > data
    rm old
    sed -i 's/"Version"="1.0"/"Version"="2.0"/' "$prefix/user.reg"
    printf '\n[Software\\\\Quest\\\\Extra]\n"On"=dword:00000001\n' >> "$prefix/user.reg"
    {
        printf '\n[Software\\\\Microsoft\\\\Windows\\\\CurrentVersion\\\\Uninstall\\\\Quest]\n'
        printf '"DisplayName"="Quest"\n"DisplayVersion"="2.0"\n'
        printf '"InstallLocation"="c:\\\\games\\\\quest\\\\"\n'
    } >> "$prefix/system.reg"
"#;

/// Installs Quest with two data files, in `setup`.
fn install_quest_to_patch(console: &mut Console) -> TestResult {
    install_quest(
        console,
        r#"cat "$prefix/user.reg" > "$prefix/drive_c/users/seen""#,
    )?;
    let quest = console.path("staging/setup/drive_c/Games/Quest");
    fs::write(quest.join("data"), "one\n")?;
    fs::write(quest.join("old"), "")?;
    fs::rename(console.path("staging/setup"), console.path("setup"))?;
    Ok(fs::remove_dir_all(console.path("staging"))?)
}

#[test]
fn a_patch_finds_the_game_and_writes_only_what_it_changes() -> TestResult {
    for display in [None, Some("wayland-7")] {
        let mut console = Console::new()?;
        install_quest_to_patch(&mut console)?;
        assert_eq!(console.update(display, PATCH)?, Some(0));

        let quest = console.path("staging/setup/drive_c/Games/Quest");
        assert_eq!(names_in(&quest)?, ["data", "old"]);
        assert_eq!(fs::read_to_string(quest.join("data"))?, "two\n");
        // What hides the file that the patch deleted.
        let old = fs::symlink_metadata(quest.join("old"))?;
        assert!(old.file_type().is_char_device() && old.rdev() == 0);
        assert_eq!(
            fs::read_to_string(console.path("staging/programs.toml"))?,
            r#"[[programs]]
name = "Quest"
version = "2.0"
folder = "drive_c/Games/Quest"
"#
        );
        // The game is as it was.
        let game = console.path("setup");
        assert_eq!(
            fs::read_to_string(game.join("drive_c/Games/Quest/data"))?,
            "one\n"
        );
        assert!(fs::read_to_string(game.join("user.reg"))?.ends_with(QUEST_KEY));
    }
    Ok(())
}

#[test]
fn a_patch_made_for_another_game_fails() -> TestResult {
    let mut console = Console::new()?;
    assert_eq!(console.install("nsis", "")?, Some(0));
    fs::rename(console.path("staging/setup"), console.path("setup"))?;
    assert_eq!(console.update(None, PATCH)?, Some(3));
    Ok(())
}

#[test]
fn a_player_s_registry_follows_the_game_forward_and_back() -> TestResult {
    let mut console = Console::new()?;
    install_quest_to_patch(&mut console)?;
    let program = "drive_c/Games/Quest/quest.exe";
    let user = console.path("saves/ann/environment/user.reg");
    let user = || fs::read_to_string(&user);

    // Wine writes the whole of it for a player, who chooses another language.
    assert_eq!(console.start_of("setup", program, "ann")?.status()?, 0);
    let own = fs::read_to_string(console.path("setup/user.reg"))?;
    fs::write(
        console.path("saves/ann/environment/user.reg"),
        own.replace("\"fr\"", "\"en\""),
    )?;

    assert_eq!(console.update(None, PATCH)?, Some(0));
    // The library puts the two layers together.
    let quest = "drive_c/Games/Quest/quest.exe";
    fs::copy(
        console.path("setup").join(quest),
        console.path("staging/setup").join(quest),
    )?;
    for player in ["ann", "bob"] {
        let status = console
            .start_of("staging/setup", program, player)?
            .status()?;
        assert_eq!(status, 0);
        let seen = console.path(format!("saves/{player}/environment/drive_c/users/seen"));
        let seen = fs::read_to_string(seen)?;
        assert!(seen.contains(r#""Version"="2.0""#), "{player}: {seen}");
        assert!(
            seen.contains(r"[Software\\Quest\\Extra]"),
            "{player}: {seen}"
        );
        let language = if player == "ann" { "en" } else { "fr" };
        assert!(seen.contains(&format!("\"Language\"=\"{language}\"")));
    }

    // Back to the version before.
    assert_eq!(console.start_of("setup", program, "ann")?.status()?, 0);
    let back = user()?;
    assert!(back.contains(r#""Version"="1.0""#), "{back}");
    assert!(back.contains(r#""Language"="en""#), "{back}");
    assert!(!back.contains("Extra"), "{back}");
    assert_eq!(
        names_in(&console.path("saves/ann"))?,
        ["environment", "registry.toml"]
    );
    Ok(())
}

#[test]
fn a_registry_that_the_engine_does_not_know_keeps_the_game_from_starting() -> TestResult {
    let mut console = Console::new()?;
    install_quest_to_patch(&mut console)?;
    assert_eq!(console.update(None, PATCH)?, Some(0));
    fs::create_dir_all(console.path("saves/ann/environment"))?;
    let user = console.path("saves/ann/environment/user.reg");
    fs::write(&user, "WINE REGISTRY Version 3\n")?;
    let quest = "drive_c/Games/Quest/quest.exe";
    fs::copy(
        console.path("setup").join(quest),
        console.path("staging/setup").join(quest),
    )?;
    let status = console.start_of("staging/setup", quest, "ann")?.status()?;
    assert_eq!(status, 1);
    assert_eq!(fs::read_to_string(user)?, "WINE REGISTRY Version 3\n");
    Ok(())
}

#[test]
fn a_crash_cannot_be_reported_outside_a_unit() -> TestResult {
    let status = Command::new(env!("CARGO_BIN_EXE_hearth-pc"))
        .arg("report-crash")
        .env_remove("RUNTIME_DIRECTORY")
        .status()?;
    assert_eq!(status.code(), Some(1));
    Ok(())
}
