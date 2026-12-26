//! Asks one question to the computers of the home network, and answers in JSON on the
//! standard output, a line for each answer. The shell starts it in a unit of its own.
//!
//! When it cannot answer, it says why on the error output and ends with a status other than
//! zero: that of [`status`] when the player can do something about it.

use std::fs::{self, File};
use std::io::{self, Write};
use std::net::{IpAddr, SocketAddr};
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};
use hearth_gamestream::computer::Computer;
use hearth_gamestream::host::{self, Host};
use hearth_gamestream::library::{self, Library};
use hearth_gamestream::{Error, Result, discovery, pairing, wake};
use rustix::stdio::dup2_stdout;
use serde::Serialize;

/// How long a computer has to wake, and the pause after each time that it is called and
/// looked for.
const WAKE_TIMEOUT: Duration = Duration::from_secs(60);
const WAKE_PAUSE: Duration = Duration::from_secs(2);

#[derive(Parser)]
#[command(
    version,
    about = "Finds, pairs and asks the computers whose games are played here"
)]
struct Args {
    /// The library of the protocol.
    #[arg(long, value_name = "FILE", default_value = library::PATH)]
    library: PathBuf,
    #[command(subcommand)]
    question: Question,
}

#[derive(Subcommand)]
enum Question {
    /// Which computers are on the network?
    Find,
    /// Pairs with a computer: shows four digits, then waits for them to be typed on it.
    Pair {
        /// Its address, with its port when it is not the usual one.
        #[arg(long, value_name = "ADDRESS", value_parser = address)]
        address: SocketAddr,
        /// What it calls the console while it waits for the digits.
        #[arg(long)]
        console: String,
        /// The empty directory to keep it in.
        #[arg(long, value_name = "DIRECTORY")]
        directory: PathBuf,
    },
    /// Does a paired computer answer, where, and what is open on it?
    Status(Kept),
    /// Wakes a paired computer, and answers as `status` once it does.
    Wake(Kept),
    /// What does a paired computer offer?
    Games(Kept),
    /// Writes the cover of a game, in PNG.
    Cover {
        #[command(flatten)]
        kept: Kept,
        #[arg(long, value_name = "NUMBER")]
        game: u32,
        #[arg(long, value_name = "FILE")]
        output: PathBuf,
    },
    /// Closes a game, if it is the one open.
    Close {
        #[command(flatten)]
        kept: Kept,
        #[arg(long, value_name = "NUMBER")]
        game: u32,
    },
}

#[derive(clap::Args)]
struct Kept {
    /// Where the paired computer is kept.
    #[arg(long, value_name = "DIRECTORY")]
    directory: PathBuf,
}

impl Kept {
    fn computer(&self) -> Result<Computer> {
        Computer::load(&self.directory)
    }
}

#[derive(Serialize)]
struct Digits<'a> {
    digits: &'a str,
}

#[derive(Serialize)]
struct Paired<'a> {
    name: &'a str,
}

/// What a paired computer answered, and where: its address may not be the one kept.
#[derive(Serialize)]
struct Status {
    name: String,
    address: SocketAddr,
    open: Option<u32>,
}

fn main() -> ExitCode {
    match answer(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            status(&error)
        }
    }
}

/// What the shell tells apart. Two is clap's.
fn status(error: &Error) -> ExitCode {
    ExitCode::from(match error {
        Error::Unreachable(_) => 3,
        Error::NotPaired => 4,
        Error::OtherComputer => 5,
        Error::WrongPin => 6,
        Error::Expired => 7,
        _ => 1,
    })
}

fn answer(args: Args) -> Result<()> {
    // The library writes its log on the standard output, which is for the answers.
    let mut answers = File::from(io::stdout().as_fd().try_clone_to_owned()?);
    dup2_stdout(io::stderr()).map_err(io::Error::from)?;

    let library = || Library::load(&args.library);
    match args.question {
        Question::Find => say(&mut answers, &host::find()?),
        Question::Pair {
            address,
            console,
            directory,
        } => {
            let computer = pairing::pair(&library()?, address, &console, &directory, |digits| {
                say(&mut answers, &Digits { digits })
            })?;
            say(
                &mut answers,
                &Paired {
                    name: &computer.name,
                },
            )
        }
        Question::Status(kept) => {
            let status = locate(&library()?, &mut kept.computer()?)?;
            say(&mut answers, &status)
        }
        Question::Wake(kept) => {
            let status = wake(&library()?, &mut kept.computer()?)?;
            say(&mut answers, &status)
        }
        Question::Games(kept) => {
            let computer = kept.computer()?;
            say(&mut answers, &Host::new(&library()?, &computer)?.games()?)
        }
        Question::Cover { kept, game, output } => {
            let computer = kept.computer()?;
            let cover = Host::new(&library()?, &computer)?.cover(game)?;
            Ok(fs::write(output, cover)?)
        }
        Question::Close { kept, game } => {
            let computer = kept.computer()?;
            Host::new(&library()?, &computer)?.close(game)
        }
    }
}

fn say(answers: &mut File, answer: &impl Serialize) -> Result<()> {
    let mut line = serde_json::to_vec(answer).map_err(io::Error::from)?;
    line.push(b'\n');
    Ok(answers.write_all(&line)?)
}

fn locate(library: &Library, computer: &mut Computer) -> Result<Status> {
    let info = host::locate(library, computer)?;
    Ok(Status {
        name: info.name,
        address: computer.address,
        open: info.open,
    })
}

/// Calls a computer until it answers, even if another has its address meanwhile. One that never
/// gave its hardware address is only asked.
fn wake(library: &Library, computer: &mut Computer) -> Result<Status> {
    let end = Instant::now() + WAKE_TIMEOUT;
    loop {
        if let Some(hardware_address) = computer.hardware_address {
            wake::wake(hardware_address)?;
        }
        match locate(library, computer) {
            Err(Error::Unreachable(_) | Error::OtherComputer)
                if computer.hardware_address.is_some() && Instant::now() < end =>
            {
                thread::sleep(WAKE_PAUSE);
            }
            answer => return answer,
        }
    }
}

/// Reads an address that the player typed.
fn address(text: &str) -> std::result::Result<SocketAddr, String> {
    text.parse()
        .or_else(|_| {
            text.parse()
                .map(|address: IpAddr| SocketAddr::new(address, discovery::DEFAULT_PORT))
        })
        .map_err(|_| "not the address of a computer".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_may_have_its_port() {
        assert_eq!(address("10.0.0.2"), Ok(([10, 0, 0, 2], 47989).into()));
        assert_eq!(address("10.0.0.2:5000"), Ok(([10, 0, 0, 2], 5000).into()));
        assert!(address("10.0.0").is_err());
    }
}
