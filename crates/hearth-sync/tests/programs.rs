//! Two consoles, each with its shell and its own program, on the network of this machine.

mod home;

use std::thread;
use std::time::{Duration, Instant};

use hearth_peer::{Answer, Event, Item, Request, TransferState};
use hearth_sync::Notice;

use home::memory::TestResult;
use home::{Console, LIMIT, pair};

fn console(name: &'static str) -> TestResult<Console> {
    Console::with_program(name, env!("CARGO_BIN_EXE_hearth-sync").into())
}

#[test]
fn two_consoles_pair_and_exchange_a_save_and_a_game() -> TestResult {
    let mut one = console("One")?;
    let other = console("Other")?;
    let earlier = Item::Save(one.store.add_save(b"a save from before")?);
    pair(&one, &other)?;
    assert_eq!(other.wait_files(&earlier)?, [b"a save from before"]);

    let later = Item::Save(other.store.add_save(b"a save from after")?);
    other.client()?.changed();
    assert_eq!(one.wait_files(&later)?, [b"a save from after"]);

    let content: Vec<u8> = (0..4_000_000u32).map(|byte| (byte % 251) as u8).collect();
    let game = one
        .store
        .add_game(&[("disc.bin", &content), ("disc.cue", b"a sheet")])?;
    one.client()?.changed();
    other.client()?.fetch(game.clone());
    let end = other.wait_for("the game", |notice| match notice {
        Notice::Event(Event::Transfer { game: of, state }) if *of == game => match state {
            TransferState::Done | TransferState::Failed(_) => Some(state.clone()),
            _ => None,
        },
        _ => None,
    })?;
    assert_eq!(end, TransferState::Done);
    let files = other.wait_files(&Item::Game(game.clone()))?;
    assert!(files.contains(&content) && files.contains(&b"a sheet".to_vec()));

    let client = one.client()?;
    let ask = |request| async_io::block_on(client.request(&other.id(), request));
    assert_eq!(ask(Request::KeepsGame(game))?, Answer::Yes);
    let asked = Request::Ask {
        service: "echo".to_owned(),
        body: "hello".to_owned(),
    };
    assert_eq!(ask(asked)?, Answer::Told("hello".to_owned()));

    // A program that dies takes nothing with it: the next one finds the other console again.
    one.program.as_mut().ok_or("no program")?.kill()?;
    one.wait_for("the end", |notice| (*notice == Notice::Ended).then_some(()))?;
    one.program.as_mut().ok_or("no program")?.start_again()?;
    one.wait_started()?;
    one.client()?.pair_at(other.address());
    one.wait_online(&other.id())
}

#[test]
fn a_program_ends_with_its_shell() -> TestResult {
    let mut console = console("One")?;
    drop(console.client.take());
    let program = console.program.as_mut().ok_or("no program")?;
    let begin = Instant::now();
    while !program.is_over()? {
        assert!(begin.elapsed() < LIMIT, "the program goes on");
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}
