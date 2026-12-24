//! The engine's main thread: the processes of a program, from its start to
//! their end, and its control.

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::rc::Rc;
use std::time::Duration;

use anyhow::Context as _;
use calloop::channel::Channel;
use calloop::generic::Generic;
use calloop::signals::{Signal, Signals};
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction, RegistrationToken};
use hearth_engine::SaveError;
use hearth_engine::control::{Command, Request};
use hearth_engine::unit::{cache_directory, notify_stopping, runtime_directory};
use hearth_program::child::signal_all;
use hearth_program::layers::{Mounts, Saves};
use hearth_program::{Exit, Failure, Session, StatusContext as _, namespace};
use hearth_recipe::{Kind, Recipe};
use rustix::io::Errno;
use rustix::process::{self, WaitOptions, waitpid};

use crate::compositor::Compositor;
use crate::layers::{Installed, PLAYER_LAYERS, SETUP};
use crate::link::{self, Link, Said};
use crate::{Run, network, program};

/// Time an app has to be ready for a pause, within the 2 s that the shell gives
/// `Pause()`.
const APP_PATIENCE: Duration = Duration::from_secs(1);

struct App {
    /// The process the engine started, whose status is the program's, until it
    /// ends.
    first: Option<u32>,
    /// How the engine ends, once it does.
    exit: Option<Exit>,
    session: Session,
    /// The connection of an app.
    link: Option<Link>,
    /// A pause that waits for the app to be ready, and its time limit.
    pausing: Option<(Request, RegistrationToken)>,
    saves: Saves,
    mounts: Mounts,
    signal: LoopSignal,
    handle: LoopHandle<'static, App>,
}

pub fn run(run: &Run) -> Result<Exit, Failure> {
    let mut event_loop: EventLoop<'static, App> = EventLoop::try_new().status(Exit::FAILURE)?;
    // Blocks the signals before any other thread starts, so that every thread
    // inherits the mask, and before the wait for the network. As PID 1 of the
    // unit, SIGTERM has no default action.
    let signals =
        Signals::new(&[Signal::SIGTERM, Signal::SIGINT, Signal::SIGCHLD]).status(Exit::FAILURE)?;

    let recipe = program::read_recipe(&run.recipe).status(Exit::CONTENT)?;
    // Kept until the engine ends.
    let _network = recipe.network.then(network::join).and_then(|joined| {
        joined
            .inspect_err(|error| tracing::error!("no network: {error:#}"))
            .ok()
    });
    // While the process has a single thread.
    namespace::enter().status(Exit::FAILURE)?;
    tracing::info!(id = recipe.id, revision = recipe.revision, "starting");
    let compositor = Compositor::connect().status(Exit::WaylandLost.status())?;
    let saves = Saves::open(&run.save_dir, PLAYER_LAYERS).status(Exit::SaveFailed.status())?;
    let installed = Installed::open(&run.content_dir, &[SETUP, "files"]).status(Exit::CONTENT)?;

    let (requests, receiver) = calloop::channel::channel();
    let mut app = App {
        first: None,
        exit: None,
        session: Session::new(
            requests,
            run.settings.picture(),
            run.settings.vibration,
            run.settings.controller(),
        ),
        link: None,
        pausing: None,
        saves,
        mounts: Mounts::default(),
        signal: event_loop.get_signal(),
        handle: event_loop.handle(),
    };
    let played = app
        .start(run, &recipe, &installed)
        .and_then(|()| app.watch(signals, receiver, compositor))
        .and_then(|()| {
            // A program that ended before the loop watched for it.
            if !app.reap() {
                return Ok(());
            }
            event_loop
                .run(None, &mut app, |_| {})
                .context("the event loop failed")
                .status(Exit::FAILURE)
        });
    notify_stopping();
    app.close();
    played.map(|()| app.session.end(app.exit.unwrap_or(Exit::Ended)))
}

/// The engine's cache, and the part of it that is this program's for this
/// player alone.
fn cache() -> anyhow::Result<(PathBuf, PathBuf)> {
    let cache = cache_directory().context("CACHE_DIRECTORY is not set")?;
    let variable = |name| std::env::var(name).with_context(|| format!("{name} is not set"));
    let own = cache
        .join("programs")
        .join(variable("HEARTH_GAME")?)
        .join(variable("HEARTH_PROFILE")?);
    Ok((cache, own))
}

impl App {
    /// Mounts what the program sees and starts it.
    fn start(&mut self, run: &Run, recipe: &Recipe, installed: &Installed) -> Result<(), Failure> {
        let (cache, own) = cache().status(Exit::FAILURE)?;
        let runtime = runtime_directory().status(Exit::FAILURE)?;
        self.session.listen().status(Exit::FAILURE)?;
        installed
            .mount(&mut self.mounts, &self.saves, &own)
            .and_then(|()| {
                [&run.content_dir, self.saves.path(), &cache, &runtime]
                    .into_iter()
                    .try_for_each(|directory| self.mounts.hide(directory))
            })
            .and_then(|()| {
                if recipe.network {
                    self.mounts
                        .bind(Path::new("/dev/null"), &network::socket()?)?;
                }
                Ok(())
            })
            .map_err(|error| Failure {
                status: match SaveError::of(&error) {
                    SaveError::NoSpace => Exit::SaveFailed.status(),
                    SaveError::Failed => Exit::FAILURE,
                },
                error,
            })?;
        if recipe.kind == Kind::App {
            self.serve_app().status(Exit::FAILURE)?;
        }
        let mut program =
            program::process(&recipe.start(installed.given(), &run.settings.values()))
                .context("the recipe starts nothing")
                .status(Exit::CONTENT)?;
        if self.link.is_some() {
            program.env("HEARTH_APP", link::SOCKET);
        }
        let first = program::spawn(&mut program)?;
        self.first = Some(first.id());
        self.session.started();
        Ok(())
    }

    /// Listens to the app.
    fn serve_app(&mut self) -> anyhow::Result<()> {
        let (link, listener) = Link::listen(self.session.controller())?;
        self.link = Some(link);
        self.handle
            .insert_source(
                Generic::new(listener, Interest::READ, Mode::Level),
                |_, listener, app| {
                    if let Some(stream) = app.link.as_mut().and_then(|link| link.accept(listener)) {
                        app.follow_app(stream);
                    }
                    Ok(PostAction::Continue)
                },
            )
            .map_err(|e| e.error)
            .context("cannot wait for the app")?;
        Ok(())
    }

    fn follow_app(&self, stream: Rc<UnixStream>) {
        let followed = self.handle.insert_source(
            Generic::new(stream, Interest::READ, Mode::Level),
            |_, stream, app| {
                let said = app
                    .link
                    .as_mut()
                    .map_or(Said::Gone, |link| link.read(stream));
                Ok(match said {
                    // An app that is gone may have crashed, which the end of
                    // its process tells before the pause has to be answered.
                    Said::Gone => PostAction::Remove,
                    Said::Nothing => PostAction::Continue,
                    Said::Ready => {
                        app.finish_pause();
                        PostAction::Continue
                    }
                })
            },
        );
        if let Err(error) = followed {
            tracing::warn!(error = %error.error, "cannot listen to the app");
        }
    }

    /// Has the event loop follow the program, the shell and the compositor.
    fn watch(
        &self,
        signals: Signals,
        requests: Channel<Request>,
        compositor: Compositor,
    ) -> Result<(), Failure> {
        self.handle
            .insert_source(signals, |event, (), app| match event.signal() {
                Signal::SIGCHLD => {
                    app.reap();
                }
                signal => {
                    tracing::info!(?signal, "stopping");
                    app.stop(Exit::Ended);
                }
            })
            .map_err(|e| e.error)
            .status(Exit::FAILURE)?;
        self.handle
            .insert_source(requests, |event, (), app| {
                if let calloop::channel::Event::Msg(request) = event {
                    app.control(request);
                }
            })
            .map_err(|e| e.error)
            .status(Exit::FAILURE)?;
        self.handle
            .insert_source(
                Generic::new(compositor, Interest::READ, Mode::Level),
                |_, compositor, app| {
                    if !compositor.is_gone() {
                        return Ok(PostAction::Continue);
                    }
                    tracing::warn!("the compositor is gone");
                    app.stop(Exit::WaylandLost);
                    Ok(PostAction::Remove)
                },
            )
            .map_err(|e| e.error)
            .status(Exit::FAILURE)?;
        self.handle
            .insert_source(
                Timer::from_duration(Session::SYNC_INTERVAL),
                |_, (), app| {
                    app.session.sync(&app.saves);
                    TimeoutAction::ToDuration(Session::SYNC_INTERVAL)
                },
            )
            .map_err(|e| e.error)
            .status(Exit::FAILURE)?;
        Ok(())
    }

    /// Collects the processes that have ended, and returns whether some are
    /// left: as PID 1 of the unit, the engine is given those whose parent is
    /// gone.
    fn reap(&mut self) -> bool {
        loop {
            match waitpid(None, WaitOptions::NOHANG) {
                Ok(Some((pid, status))) => {
                    let first =
                        |first: &mut u32| u32::try_from(pid.as_raw_nonzero().get()) == Ok(*first);
                    if self.first.take_if(first).is_some() {
                        let status =
                            std::os::unix::process::ExitStatusExt::from_raw(status.as_raw());
                        self.first_ended(status);
                    }
                }
                Ok(None) => return true,
                Err(Errno::INTR) => {}
                Err(_) => {
                    self.exit.get_or_insert(Exit::Ended);
                    self.signal.stop();
                    return false;
                }
            }
        }
    }

    /// The program may go on in the processes it leaves, unless it crashed.
    fn first_ended(&mut self, status: ExitStatus) {
        tracing::info!(%status, "the first process ended");
        if !status.success() {
            self.stop(Exit::Crashed);
        }
    }

    /// Ends every process of the program, then the engine with `exit`.
    fn stop(&mut self, exit: Exit) {
        if self.exit.is_some() {
            return;
        }
        self.exit = Some(exit);
        if let Err(error) = self.end_processes() {
            tracing::error!("cannot end the program: {error:#}");
            self.signal.stop();
        }
    }

    fn end_processes(&self) -> anyhow::Result<()> {
        signal_all(process::Signal::TERM)?;
        self.handle
            .insert_source(Timer::from_duration(Session::STOP_TIMEOUT), |_, (), app| {
                tracing::warn!("the program did not end in time");
                if let Err(error) = signal_all(process::Signal::KILL) {
                    tracing::error!("cannot kill the program: {error:#}");
                    app.signal.stop();
                }
                TimeoutAction::Drop
            })
            .map_err(|e| e.error)
            .context("cannot set a time limit")?;
        Ok(())
    }

    /// Obeys a control request. Once the engine is exiting, none is answered:
    /// a pause must not report success while the program ends.
    fn control(&mut self, request: Request) {
        if self.exit.is_some() {
            return;
        }
        self.finish_pause();
        let command = request.command();
        if command == Command::Pause
            && !self.session.is_paused()
            && self.link.as_mut().is_some_and(Link::announce_pause)
        {
            match self.limit_pause() {
                Ok(limit) => {
                    self.pausing = Some((request, limit));
                    // Leaves little to sync once the app is ready.
                    self.session.sync(&self.saves);
                    return;
                }
                Err(error) => tracing::warn!("the pause does not wait for the app: {error:#}"),
            }
        }
        self.session.answer(request, &self.saves);
        if let Some(link) = &mut self.link {
            match command {
                Command::Resume => link.resumed(),
                Command::ButtonLabels(_) | Command::ConfirmButton(_) => {
                    link.set_hints(self.session.controller());
                }
                _ => {}
            }
        }
    }

    /// Gives the app no more than [`APP_PATIENCE`] before the pause.
    fn limit_pause(&self) -> anyhow::Result<RegistrationToken> {
        self.handle
            .insert_source(Timer::from_duration(APP_PATIENCE), |_, (), app| {
                app.finish_pause();
                TimeoutAction::Drop
            })
            .map_err(|e| e.error)
            .context("cannot set a time limit")
    }

    /// Answers the pause that waits for the app, if there is one.
    fn finish_pause(&mut self) {
        if let Some((request, limit)) = self.pausing.take() {
            self.handle.remove(limit);
            if self.exit.is_none() {
                self.session.answer(request, &self.saves);
            }
        }
    }

    /// Leaves what the program wrote on the storage, and nothing of the
    /// engine's beside it.
    fn close(&mut self) {
        self.session.sync(&self.saves);
        if let Err(error) = self
            .mounts
            .unmount()
            .and_then(|()| self.saves.remove_work())
        {
            tracing::warn!("{error:#}");
        }
    }
}
