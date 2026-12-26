//! `hearth-computer` with a real Sunshine, which the tests start and answer as a player does.
//!
//! They need `sunshine` and `avahi-daemon` installed, a display, and the built library in
//! `HEARTH_LIBRARIES_DIR`.

mod computer;
mod streaming;

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use tempfile::TempDir;

use computer::Computer;

const UNREACHABLE: i32 = 3;
const FORGOTTEN: i32 = 4;
const OTHER_COMPUTER: i32 = 5;
const WRONG_DIGITS: i32 = 6;

/// The program, to be given its question.
fn hearth_computer() -> Result<Command> {
    let libraries = std::env::var_os("HEARTH_LIBRARIES_DIR").context("HEARTH_LIBRARIES_DIR")?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_hearth-computer"));
    command
        .arg("--library")
        .arg(Path::new(&libraries).join("libmoonlight-common-c.so"));
    Ok(command)
}

/// A pairing that shows its digits and waits.
struct Pairing {
    program: Child,
    answers: BufReader<std::process::ChildStdout>,
    digits: String,
}

impl Pairing {
    fn start(computer: &Computer, directory: &Path) -> Result<Self> {
        let mut program = hearth_computer()?
            .args(["pair", "--console", "Living room"])
            .args(["--address", &computer.address()])
            .arg("--directory")
            .arg(directory)
            .stdout(Stdio::piped())
            .spawn()?;
        let mut answers = BufReader::new(program.stdout.take().context("no output")?);
        let mut line = String::new();
        answers.read_line(&mut line)?;
        let answer: Value = serde_json::from_str(&line)?;
        let digits = answer["digits"].as_str().context("no digits")?.to_owned();
        ensure!(digits.len() == 4, "{digits:?}");
        Ok(Self {
            program,
            answers,
            digits,
        })
    }

    /// Its last answer, and how it ended.
    fn end(mut self) -> Result<(String, Option<i32>)> {
        let mut line = String::new();
        self.answers.read_line(&mut line)?;
        Ok((line, self.program.wait()?.code()))
    }
}

/// A computer that is paired, and where the console keeps it.
struct Paired(TempDir);

impl Paired {
    fn new(computer: &Computer) -> Result<Self> {
        let directory = tempfile::tempdir()?;
        let pairing = Pairing::start(computer, directory.path())?;
        computer.type_digits(&pairing.digits)?;
        let (answer, status) = pairing.end()?;
        ensure!(status == Some(0), "the pairing ended with {status:?}");
        let answer: Value = serde_json::from_str(&answer)?;
        assert_eq!(answer, json!({ "name": computer.name }));
        Ok(Self(directory))
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn ask(&self, question: &str, options: &[&str]) -> Result<Output> {
        Ok(hearth_computer()?
            .arg(question)
            .arg("--directory")
            .arg(self.0.path())
            .args(options)
            .stderr(Stdio::inherit())
            .output()?)
    }

    fn answer(&self, question: &str) -> Result<Value> {
        let output = self.ask(question, &[])?;
        ensure!(output.status.success(), "{question}: {}", output.status);
        Ok(serde_json::from_slice(&output.stdout)?)
    }

    fn open(&self) -> Result<Value> {
        Ok(self.answer("status")?["open"].clone())
    }
}

#[test]
fn a_paired_computer_gives_its_games_and_closes_the_one_asked() -> Result<()> {
    let computer = Computer::start("Games", 20_000)?;
    let paired = Paired::new(&computer)?;

    let status = paired.answer("status")?;
    let address = format!("127.0.0.1:{}", computer.https_port());
    assert_eq!(
        status,
        json!({ "name": "Games", "address": address, "open": null })
    );

    let games = paired.answer("games")?;
    let titles: Vec<_> = games
        .as_array()
        .context("no list")?
        .iter()
        .map(|game| game["title"].as_str())
        .collect();
    assert_eq!(titles, ["Desktop", "Tower & Sons", "Short"].map(Some));
    let tower = games[1]["number"].as_u64().context("no number")?;
    let number = tower.to_string();

    let cover = paired.file("cover.png");
    let output = cover.to_str().context("a path")?;
    let answer = paired.ask("cover", &["--game", &number, "--output", output])?;
    assert!(answer.status.success());
    assert!(fs::read(&cover)?.starts_with(b"\x89PNG"));

    computer.launch(
        &paired.file("console.pem"),
        &paired.file("console.key"),
        tower,
    )?;
    assert_eq!(paired.open()?, tower);
    assert!(paired.ask("close", &["--game", "1"])?.status.success());
    assert_eq!(paired.open()?, tower, "another game was closed");
    assert!(paired.ask("close", &["--game", &number])?.status.success());
    assert_eq!(paired.open()?, Value::Null);
    Ok(())
}

#[test]
fn a_computer_that_forgot_the_console_has_to_be_paired_again() -> Result<()> {
    let computer = Computer::start("Forgetful", 21_000)?;
    let paired = Paired::new(&computer)?;
    computer.forget_consoles()?;
    let answer = paired.ask("games", &[])?;
    assert_eq!(answer.status.code(), Some(FORGOTTEN));
    drop(computer);
    let answer = paired.ask("status", &[])?;
    assert_eq!(answer.status.code(), Some(UNREACHABLE));
    Ok(())
}

#[test]
fn wrong_digits_pair_nothing() -> Result<()> {
    let computer = Computer::start("Careful", 22_000)?;
    let directory = tempfile::tempdir()?;
    let pairing = Pairing::start(&computer, directory.path())?;
    let wrong = if pairing.digits == "0000" {
        "1111"
    } else {
        "0000"
    };
    computer.type_digits(wrong)?;
    assert_eq!(pairing.end()?, (String::new(), Some(WRONG_DIGITS)));
    assert!(!directory.path().join("computer.toml").exists());
    Ok(())
}

#[test]
fn a_computer_is_found_where_it_moved_and_never_taken_for_another() -> Result<()> {
    let computer = Computer::start("Moved", 23_000)?;
    let paired = Paired::new(&computer)?;
    let other = Computer::start("Other", 24_000)?;

    let found = hearth_computer()?.arg("find").output()?;
    let found: Vec<Value> = serde_json::from_slice(&found.stdout)?;
    for computer in [&computer, &other] {
        let is_found = found.iter().any(|found| {
            let address = found["address"].as_str().unwrap_or_default();
            found["name"] == computer.name && address.ends_with(&format!(":{}", computer.port))
        });
        assert!(is_found, "{} is not in {found:?}", computer.name);
    }

    // The other one now has its last address.
    let record = fs::read_to_string(paired.file("computer.toml"))?;
    let port = |computer: &Computer| computer.https_port().to_string();
    let record = record.replace(&port(&computer), &port(&other));
    fs::write(paired.file("computer.toml"), record)?;

    let answer = paired.ask("games", &[])?;
    assert_eq!(answer.status.code(), Some(OTHER_COMPUTER));
    let status = paired.answer("status")?;
    assert_eq!(status["name"], "Moved");
    let address = status["address"].as_str().context("no address")?;
    assert!(address.ends_with(&port(&computer)), "{address}");
    Ok(())
}
