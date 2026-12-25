//! What the shell knows and asks of a running program.

use std::time::{Duration, Instant};

use calloop::channel::Sender;
use hearth_engine::control::{Command, Control, Publisher, Request, Speed, State, Status};
use hearth_engine::unit::{control_socket_path, notify_ready};
use hearth_engine::{ControllerHints, DiscStatus, PictureSettings, SaveError};

use crate::Exit;
use crate::layers::Saves;

/// The engine's side of `org.hearth.Game1`, for a program that cannot be told
/// to pause: the shell freezes the unit once `Pause()` returns.
pub struct Session {
    status: Status,
    /// Since when the program has been running, `None` while paused.
    running_since: Option<Instant>,
    /// The control socket, once it listens.
    control: Option<(Control, Publisher)>,
    requests: Sender<Request>,
}

impl Session {
    /// How often the player's files are synced while the program runs.
    pub const SYNC_INTERVAL: Duration = Duration::from_secs(5);

    /// Time the programs have to end once told to, within the unit's
    /// `TimeoutStopSec=`.
    pub const STOP_TIMEOUT: Duration = Duration::from_secs(3);

    /// A session whose requests go to `requests`, with the settings the shell
    /// started the engine with.
    pub fn new(
        requests: Sender<Request>,
        picture: PictureSettings,
        vibration: bool,
        controller: ControllerHints,
    ) -> Session {
        Session {
            status: Status {
                state: State::Running,
                play_time: Duration::ZERO,
                save_error: None,
                picture,
                vibration,
                controller,
                discs: DiscStatus::default(),
                speed: None,
                console_busy: false,
            },
            running_since: None,
            control: None,
            requests,
        }
    }

    /// Listens to the shell.
    pub fn listen(&mut self) -> anyhow::Result<()> {
        let path = control_socket_path()?;
        self.control = Some(Control::listen(&path, self.status, self.requests.clone())?);
        Ok(())
    }

    /// Tells the shell that the program was started, once the session listens.
    pub fn started(&mut self) {
        self.running_since = Some(Instant::now());
        notify_ready();
        tracing::info!("started");
    }

    /// Time the program has been running, pauses excluded.
    pub fn play_time(&self) -> Duration {
        self.status.play_time
            + self
                .running_since
                .map_or(Duration::ZERO, |since| since.elapsed())
    }

    /// Whether the program has started, and is not paused.
    pub fn is_running(&self) -> bool {
        self.running_since.is_some()
    }

    /// Tells the shell whether the console keeps up with the program.
    pub fn set_speed(&mut self, speed: Speed) {
        if self.status.speed == Some(speed) {
            return;
        }
        self.status.speed = Some(speed);
        if let Some((_, publisher)) = &self.control {
            publisher.publish_speed(self.status.speed);
        }
    }

    /// Obeys a control request and answers it.
    pub fn answer(&mut self, request: Request, saves: &Saves) {
        match request.command() {
            Command::Pause => {
                self.sync(saves);
                self.status.play_time = self.play_time();
                self.running_since = None;
                self.status.state = State::Paused;
                tracing::info!("paused");
            }
            Command::Resume => {
                self.running_since.get_or_insert_with(Instant::now);
                self.status.state = State::Running;
                tracing::info!("resumed");
            }
            // The program draws its own picture.
            Command::Picture(picture) => self.status.picture.picture = picture,
            Command::Surround(surround) => self.status.picture.surround = surround,
            Command::FillScreen(fill) => self.status.picture.fill_screen = fill,
            Command::Vibration(vibration) => self.status.vibration = vibration,
            Command::ButtonLabels(labels) => self.status.controller.button_labels = labels,
            Command::ConfirmButton(button) => self.status.controller.confirm_button = button,
            Command::ConsoleBusy(busy) => self.status.console_busy = busy,
            // Refused before it gets here: there is no disc to change.
            Command::Disc(_) => {}
        }
        request.reply(self.status);
    }

    pub fn is_paused(&self) -> bool {
        self.status.state == State::Paused
    }

    /// The buttons of the player's controller, as the shell last said.
    pub fn controller(&self) -> ControllerHints {
        self.status.controller
    }

    /// Puts what the program wrote on the storage. A failure stays reported
    /// until the program ends: a later sync can succeed without the lost data.
    pub fn sync(&mut self, saves: &Saves) {
        if let Err(error) = saves.sync() {
            tracing::error!("{error:#}");
            self.status
                .save_error
                .get_or_insert_with(|| SaveError::of(&error));
            if let Some((_, publisher)) = &self.control {
                publisher.publish_save_error(self.status.save_error);
            }
        }
    }

    /// The exit of an engine that would end with `exit`. The control socket
    /// stays open until then, so that a pending call only ends with the
    /// process.
    pub fn end(self, exit: Exit) -> Exit {
        let exit = match self.status.save_error {
            Some(_) => Exit::SaveFailed,
            None => exit,
        };
        tracing::info!(?exit, "exiting");
        exit
    }
}
