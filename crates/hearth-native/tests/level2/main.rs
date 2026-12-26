//! Level 2 scenarios: the real engine and its layers, with shell scripts in
//! place of programs.
//!
//! They need user namespaces without privileges, and a user other than root:
//! root keeps its privileges in the programs it starts.

mod harness;
mod link;

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::time::Instant;

use hearth_test_unit::{Unit, wait_for};

use crate::harness::Console;

type TestResult = anyhow::Result<()>;

/// Runs until it is told to end.
const FOREVER: &str = "echo $$ > ~/started; while :; do sleep 0.02; done";

/// Starts a program that runs until it is told to end, and waits until it runs.
fn play_forever(console: &mut Console, script: &str) -> anyhow::Result<Unit> {
    let mut unit = console.play("ann", script)?;
    unit.ready()?;
    wait_for(&console.path("saves/ann/home/started"))?;
    Ok(unit)
}

#[test]
fn a_program_gets_what_its_recipe_says() -> TestResult {
    let mut console = Console::new()?;
    console.write("game/files/given/original.exa", "the original")?;
    let script = r#"
        for argument; do echo "$argument"; done > ~/arguments
        env | cut -d= -f1 | sort | grep -vx -e _ -e PWD -e SHLVL -e OLDPWD > ~/names
        echo "$QUEST_SIZE $HOME $SDL_JOYSTICK_DISABLE_UDEV $(pwd)" > ~/values
        cat "$1" > ~/original
    "#;
    assert_eq!(console.play("ann", script)?.status()?, 0);
    let home = console.path("saves/ann/home");
    assert_eq!(
        fs::read_to_string(home.join("arguments"))?,
        "/run/hearth/files/original.exa\n--language=french\n--name=-Zoé $HOME\n"
    );
    assert_eq!(
        fs::read_to_string(home.join("values"))?,
        "large /run/hearth/home 1 /run/hearth/program\n"
    );
    assert_eq!(fs::read_to_string(home.join("original"))?, "the original");
    let names = fs::read_to_string(home.join("names"))?;
    for name in ["NOTIFY_SOCKET", "RUNTIME_DIRECTORY", "HEARTH_PROFILE"] {
        assert!(!names.contains(name), "the program gets {name}");
    }
    Ok(())
}

#[test]
fn each_layer_covers_those_below_and_the_player_s_is_written() -> TestResult {
    let mut console = Console::new()?;
    for (layer, files) in [("content", "abcd"), ("files", "bcd"), ("setup", "cd")] {
        for file in files.chars() {
            console.write(&format!("game/{layer}/program/{file}"), layer)?;
        }
    }
    console.write("game/content/home/.quest", "content")?;
    let script = r#"
        echo changed > d
        echo $(cat a) $(cat b) $(cat c) $(cat d) $(cat ~/.quest) > read
        echo changed > ~/.quest
    "#;
    assert_eq!(console.play("ann", script)?.status()?, 0);
    let saves = console.path("saves/ann");
    assert_eq!(
        fs::read_to_string(saves.join("program/read"))?,
        "content files setup changed content\n"
    );
    assert_eq!(fs::read_to_string(saves.join("home/.quest"))?, "changed\n");
    assert_eq!(
        fs::read_to_string(console.path("game/content/home/.quest"))?,
        "content"
    );
    // Only the two layers are left: a work directory would keep the library
    // from deleting the save.
    assert_eq!(fs::read_dir(&saves)?.count(), 2);

    let look = "[ ! -e read ] && [ $(cat ~/.quest) = content ]; echo $? > alone";
    assert_eq!(console.play("bob", look)?.status()?, 0);
    assert_eq!(
        fs::read_to_string(console.path("saves/bob/program/alone"))?,
        "0\n"
    );
    Ok(())
}

#[test]
fn a_cache_is_kept_for_one_player_and_never_with_the_save() -> TestResult {
    let mut console = Console::new()?;
    let script = "cat $XDG_CACHE_HOME/picture > found; echo picture > $XDG_CACHE_HOME/picture";
    for (player, found) in [("ann", ""), ("bob", ""), ("ann", "picture\n")] {
        assert_eq!(console.play(player, script)?.status()?, 0);
        let save = console.path("saves").join(player).join("program/found");
        assert_eq!(fs::read_to_string(save)?, found, "{player}");
    }
    Ok(())
}

#[test]
fn the_layers_and_the_engine_s_files_are_out_of_the_program_s_reach() -> TestResult {
    let mut console = Console::new()?;
    let hidden = ["game", "cache", "saves/ann", "unit-1/unit"]
        .map(|name| console.path(name).display().to_string());
    let hidden_all = hidden.join(" ");
    let script = format!(
        r#"
        ls -A {hidden_all} > ~/seen
        umount {hidden_all} 2> /dev/null
        unshare --user --map-root-user --mount sh -c 'umount {hidden_all} 2> /dev/null; ls -A {hidden_all}' > ~/nested
    "#
    );
    assert_eq!(console.play("ann", &script)?.status()?, 0);
    let mut directories = hidden.map(|directory| format!("{directory}:\n"));
    directories.sort();
    for seen in ["seen", "nested"] {
        assert_eq!(
            fs::read_to_string(console.path("saves/ann/home").join(seen))?,
            directories.join("\n"),
            "{seen}"
        );
    }
    Ok(())
}

#[test]
fn a_program_ends_with_its_last_process() -> TestResult {
    let mut console = Console::new()?;
    let script = "(sleep 0.3; echo late > ~/late) &";
    assert_eq!(console.play("ann", script)?.status()?, 0);
    assert_eq!(
        fs::read_to_string(console.path("saves/ann/home/late"))?,
        "late\n"
    );
    Ok(())
}

#[test]
fn a_first_process_that_fails_or_is_killed_is_a_crash() -> TestResult {
    let mut console = Console::new()?;
    for script in ["exit 4", "kill -s SEGV $$", "sleep 60 & exit 1"] {
        assert_eq!(console.play("ann", script)?.status()?, 3, "{script}");
    }
    Ok(())
}

#[test]
fn a_stop_is_passed_on_to_every_process() -> TestResult {
    let mut console = Console::new()?;
    let script = format!(
        r#"
        (trap 'echo ended > ~/ended; exit' TERM; echo > ~/trapped
        while :; do sleep 0.02; done) &
        while [ ! -e ~/trapped ]; do sleep 0.02; done
        {FOREVER}
    "#
    );
    let mut unit = play_forever(&mut console, &script)?;
    unit.signal_first("TERM")?;
    // Ended by the signal, which the shell asked for: not a crash.
    assert_eq!(unit.status()?, 0);
    assert!(console.path("saves/ann/home/ended").exists());
    Ok(())
}

#[test]
fn a_program_that_ignores_a_stop_is_killed() -> TestResult {
    let mut console = Console::new()?;
    let mut unit = play_forever(&mut console, &format!("trap '' TERM; {FOREVER}"))?;
    let asked = Instant::now();
    unit.signal_first("TERM")?;
    assert_eq!(unit.status()?, 0);
    let waited = asked.elapsed().as_secs_f32();
    assert!((3.0..5.0).contains(&waited), "{waited} s");
    Ok(())
}

#[test]
fn a_program_ends_with_the_compositor() -> TestResult {
    let mut console = Console::new()?;
    let mut unit = play_forever(&mut console, FOREVER)?;
    unit.lose_compositor()?;
    assert_eq!(unit.status()?, 6);
    Ok(())
}

#[test]
fn a_pause_is_answered_and_told() -> TestResult {
    let mut console = Console::new()?;
    let mut unit = play_forever(&mut console, FOREVER)?;
    let control = unit.control()?;
    assert_eq!(zbus::block_on(control.state())?, "running");
    zbus::block_on(control.pause())?;
    assert_eq!(zbus::block_on(control.state())?, "paused");
    assert_eq!(zbus::block_on(control.save_error())?, "");
    zbus::block_on(control.resume())?;
    assert_eq!(zbus::block_on(control.state())?, "running");
    unit.signal_first("TERM")?;
    assert_eq!(unit.status()?, 0);
    Ok(())
}

#[test]
fn what_cannot_be_read_is_told_apart() -> TestResult {
    let mut console = Console::new()?;
    fs::remove_dir(console.path("game/content/home"))?;
    assert_eq!(console.play("ann", "")?.status()?, 2);
    fs::create_dir(console.path("game/content/home"))?;
    assert_eq!(console.play("ann", "")?.status()?, 0);
    console.write("game/recipe.toml", "format = 2")?;
    assert_eq!(console.play("ann", "")?.status()?, 2);
    Ok(())
}

#[test]
fn a_program_that_cannot_start_leaves_nothing_of_the_engine_s() -> TestResult {
    let mut console = Console::new()?;
    let program = console.path("game/content/program/bin/quest");
    for (content, mode) in [("#!/bin/sh\n", 0o644), ("#!/bin/missing\n", 0o755)] {
        console.write("game/content/program/bin/quest", content)?;
        fs::set_permissions(&program, Permissions::from_mode(mode))?;
        assert_eq!(console.start("ann")?.status()?, 2, "{content} {mode:o}");
        // The two layers, without their work directories.
        assert_eq!(fs::read_dir(console.path("saves/ann"))?.count(), 2);
    }
    Ok(())
}

#[test]
fn a_save_that_cannot_be_synced_is_told() -> TestResult {
    let mut console = Console::new()?;
    // Past the longest path the kernel takes.
    let deep = r#"
        name=$(printf '%0200d' 0)
        for _ in $(seq 30); do mkdir $name && cd -P $name || exit 1; done
    "#;
    let mut unit = play_forever(&mut console, &format!("{deep}\n{FOREVER}"))?;
    let control = unit.control()?;
    zbus::block_on(control.pause())?;
    assert_eq!(zbus::block_on(control.save_error())?, "failed");
    unit.signal_first("TERM")?;
    assert_eq!(unit.status()?, 7);
    Ok(())
}

#[test]
fn a_preparation_writes_a_layer_of_its_own_from_the_player_s_files() -> TestResult {
    let mut console = Console::new()?;
    console.write("game/files/given/original.exa", "the original")?;
    console.write("game/files/program/data", "supplied")?;
    console.write("game/content/program/old", "old")?;
    let hidden = console.path("game").display().to_string();
    let script = format!(
        r#"
        [ "$1" = prepare ] && [ $# = 2 ] || exit 1
        [ -z "$(ls -A {hidden})" ] && [ -z "$QUEST_SIZE" ] || exit 1
        echo progress 0.5
        cat "$2" data > prepared
        rm old
        echo cached > $XDG_CACHE_HOME/cached
        echo done > ~/done
        sleep 60 &
    "#
    );
    assert_eq!(console.prepare(&script)?.status()?, 0);
    let setup = console.path("game/setup");
    assert_eq!(
        fs::read_to_string(setup.join("program/prepared"))?,
        "the originalsupplied"
    );
    assert_eq!(fs::read_to_string(setup.join("home/done"))?, "done\n");
    assert_eq!(fs::read_dir(&setup)?.count(), 2);

    let look = "cat prepared ~/done > ~/seen; [ ! -e old ]; echo $? >> ~/seen";
    assert_eq!(console.play("ann", look)?.status()?, 0);
    assert_eq!(
        fs::read_to_string(console.path("saves/ann/home/seen"))?,
        "the originalsupplieddone\n0\n"
    );
    Ok(())
}

#[test]
fn a_preparation_that_refuses_the_files_says_why() -> TestResult {
    let mut console = Console::new()?;
    let script = "echo progress 0.1; echo reading; echo 'not the right file' >&2; exit 4";
    assert_eq!(console.prepare(script)?.status()?, 3);
    assert_eq!(
        fs::read_to_string(console.path("game/setup/output"))?,
        "reading\nnot the right file"
    );
    Ok(())
}
