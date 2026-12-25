//! `hearth-home`: the home service
//! ([ADR 0085](../../../docs/adr/0085-the-home-service.md)), and the commands that speak to it.

use std::io::IsTerminal as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::{Context as _, bail};
use clap::{Arg, Args, CommandFactory as _, FromArgMatches as _, Parser, Subcommand};
use hearth_home::control::{Answer, Connection, Control, Request, Status};
use hearth_home::reach::Network;
use hearth_home::service::Service;
use hearth_home::settings::{Name, Settings, Size};
use hearth_library::READ_DISC;
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::iterator::Signals;
use tracing_subscriber::EnvFilter;

/// The home service of Hearth: keeps the saves and the games of the consoles of a home.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the service until it is told to stop.
    Serve(ServeArgs),
    /// Show the service that runs.
    Status(DataArgs),
}

#[derive(Args)]
struct DataArgs {
    /// The directory where the service keeps everything.
    #[arg(
        long,
        value_name = "DIRECTORY",
        env = "HEARTH_HOME_DATA",
        default_value = "/var/lib/hearth-home"
    )]
    data: PathBuf,
}

#[derive(Args)]
struct ServeArgs {
    #[command(flatten)]
    data: DataArgs,
    /// A directory of games to offer to the consoles. It is only read.
    #[arg(long, value_name = "DIRECTORY", env = "HEARTH_HOME_GAMES")]
    games: Option<PathBuf>,
    /// What the consoles call this service [default: the name of the machine].
    #[arg(long, env = "HEARTH_HOME_NAME")]
    name: Option<Name>,
    /// Addresses to answer besides those of the local network, such as 10.8.0.0/24 for a
    /// private tunnel. Several are separated by commas.
    #[arg(
        long,
        value_name = "RANGE",
        env = "HEARTH_HOME_ALLOW",
        value_delimiter = ','
    )]
    allow: Vec<Network>,
    /// What the earlier saves of all games may take, in K, M, G or T.
    #[arg(
        long,
        value_name = "SIZE",
        env = "HEARTH_HOME_HISTORY_LIMIT",
        default_value = "20G"
    )]
    history_limit: Size,
}

impl ServeArgs {
    fn settings(self) -> anyhow::Result<Settings> {
        let name = match self.name {
            Some(name) => name,
            None => Name::of_the_machine()
                .context("the name of this machine cannot be used, so give one with --name")?,
        };
        Ok(Settings {
            data: self.data.data,
            games: self.games,
            name,
            allow: self.allow,
            history_limit: self.history_limit,
        })
    }
}

fn main() -> ExitCode {
    if std::env::args_os().nth(1).as_deref() == Some(READ_DISC.as_ref()) {
        return hearth_library::read_disc();
    }
    let command = Cli::command().mut_subcommands(|command| command.mut_args(unless_empty));
    let cli = Cli::from_arg_matches(&command.get_matches()).unwrap_or_else(|error| error.exit());
    let done = match cli.command {
        Command::Serve(args) => serve(args),
        Command::Status(args) => status(&args),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("hearth-home: {error:#}");
            ExitCode::FAILURE
        }
    }
}

/// Leaves out the environment variable of an argument when it is empty, as a file of settings
/// writes one that is not set.
fn unless_empty(arg: Arg) -> Arg {
    let value = arg.get_env().and_then(std::env::var_os);
    if value.is_some_and(|value| value.is_empty()) {
        arg.env(None::<&str>)
    } else {
        arg
    }
}

fn serve(args: ServeArgs) -> anyhow::Result<()> {
    start_log();
    // First, since the first process of a container is only stopped by the signals it asks for.
    let mut signals = Signals::new([SIGTERM, SIGINT]).context("cannot wait for the end")?;
    let settings = args.settings()?;
    settings.prepare()?;
    let control = Control::take(&settings.data)?;
    let service = Arc::new(Service::new(settings)?);
    control
        .serve(move |connection, request| service.answer(connection, request))
        .context("cannot answer the terminal")?;
    signals.forever().next();
    tracing::info!("stops");
    Ok(())
}

/// Logs to stderr, without the time where the journal adds it.
fn start_log() {
    let log = tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .with_target(false);
    if std::env::var_os("JOURNAL_STREAM").is_some() {
        log.without_time().init();
    } else {
        log.init();
    }
}

fn status(args: &DataArgs) -> anyhow::Result<()> {
    match Connection::open(&args.data)?.ask(&Request::Status)? {
        Answer::Status(status) => {
            show(&status);
            Ok(())
        }
        Answer::Failed { reason } => bail!(reason),
    }
}

fn show(status: &Status) {
    println!("Name:     {}", status.name);
    println!("Version:  {}", status.version);
    println!(
        "Data:     {}, room for {}",
        status.data.display(),
        Size(status.room)
    );
    if let Some(games) = &status.games {
        println!("Games:    {}", games.display());
    }
    let networks = [&["the private ranges".to_owned()], &*status.networks].concat();
    println!("Answers:  {}", networks.join(", "));
}
