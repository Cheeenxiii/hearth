//! The game host's main thread: emulation, presentation and control.

use std::ffi::c_uint;
use std::time::{Duration, Instant};

use calloop::{LoopSignal, PostAction};

use crate::audio::Audio;
use crate::control::{Command, Publisher, Request, State, Status};
use crate::input::{Gamepads, Motor};
use crate::libretro::{self, Core, Frame, Frontend, Geometry, Memory, RumbleEffect, Timing};
use crate::pacing::Pacing;
use crate::save::{Media, Saves};
use crate::video::{Picture, PictureSettings, Window};
use crate::wayland::{Event, Wayland};

/// How the process ends; the statuses of `protocols/engine-manifest.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// SIGTERM; the save is written.
    Stopped,
    /// The GPU failed while the game ran.
    Gpu,
    /// The compositor connection broke; the save is written.
    WaylandLost,
    /// The game ended and its save could not be written.
    SaveFailed,
}

impl Exit {
    pub const FAILURE: u8 = 1;
    pub const CONTENT: u8 = 2;

    pub fn status(self) -> u8 {
        match self {
            Exit::Stopped => 0,
            Exit::Gpu => 4,
            Exit::WaylandLost => 6,
            Exit::SaveFailed => 7,
        }
    }
}

/// What the core reaches while it runs a frame.
pub struct Host {
    pub window: Window,
    pub audio: Audio,
    pub gamepads: Gamepads,
    /// Timing the core changed during the frame, applied after it.
    timing: Option<Timing>,
    /// The last video error, logged once per kind.
    video_error: Option<String>,
}

impl Host {
    pub fn new(window: Window, audio: Audio, gamepads: Gamepads) -> Host {
        Host {
            window,
            audio,
            gamepads,
            timing: None,
            video_error: None,
        }
    }
}

impl Frontend for Host {
    fn video_frame(&mut self, frame: Option<Frame<'_>>) {
        let Some(frame) = frame else { return };
        match self.window.upload(&frame) {
            Ok(()) => self.video_error = None,
            Err(error) => {
                let message = format!("{error:#}");
                if self.video_error.as_ref() != Some(&message) {
                    tracing::error!("cannot show a frame: {message}");
                    self.video_error = Some(message);
                }
            }
        }
    }

    fn audio(&mut self, samples: &[i16]) {
        self.audio.push(samples);
    }

    fn poll_input(&mut self) {
        self.gamepads.poll();
    }

    fn input(&self, port: c_uint, device: c_uint, index: c_uint, id: c_uint) -> i16 {
        let Ok(port) = usize::try_from(port) else {
            return 0;
        };
        let pad = self.gamepads.pad(port);
        // The low byte is the device type; the rest names a subclass.
        match device & 0xff {
            libretro::DEVICE_JOYPAD if id == libretro::DEVICE_ID_JOYPAD_MASK => {
                i16::from_ne_bytes(pad.buttons.to_ne_bytes())
            }
            libretro::DEVICE_JOYPAD if id < 16 => i16::from(pad.buttons >> id & 1 == 1),
            libretro::DEVICE_ANALOG => {
                let stick = match index {
                    libretro::DEVICE_INDEX_ANALOG_LEFT => pad.left,
                    libretro::DEVICE_INDEX_ANALOG_RIGHT => pad.right,
                    _ => return 0,
                };
                match id {
                    libretro::DEVICE_ID_ANALOG_X => stick.x,
                    libretro::DEVICE_ID_ANALOG_Y => stick.y,
                    _ => 0,
                }
            }
            _ => 0,
        }
    }

    fn geometry_changed(&mut self, geometry: Geometry) {
        self.window.set_geometry(geometry);
    }

    fn timing_changed(&mut self, timing: Timing) {
        self.timing = Some(timing);
    }

    fn set_rumble(&mut self, port: c_uint, effect: RumbleEffect, strength: u16) -> bool {
        let Ok(port) = usize::try_from(port) else {
            return false;
        };
        let motor = match effect {
            RumbleEffect::Strong => Motor::Strong,
            RumbleEffect::Weak => Motor::Weak,
        };
        self.gamepads.set_rumble(port, motor, strength)
    }
}

pub struct App {
    core: Core,
    host: Host,
    saves: Saves,
    wayland: Wayland,
    loop_signal: LoopSignal,
    pacing: Pacing,
    state: State,
    /// Time the game ran before the current run.
    played: Duration,
    running_since: Option<Instant>,
    /// A frame callback has been requested and not delivered yet.
    callback_pending: bool,
    exit: Option<Exit>,
    publisher: Publisher,
    placement: Placement,
    /// The compositor placed the game on an output, and the game has not
    /// been started on it yet.
    entered: bool,
}

/// Whether the compositor has placed the game on an output. A game that
/// starts with "Original screen" waits for it before it settles the screen.
enum Placement {
    /// Nothing runs and the game is not reported ready: `ready` reports it
    /// once placed, and `held` are the control requests that came before.
    ///
    /// `held` stays short: the requests come from the game manager over one
    /// socket, and each call waits for its answer. A request dropped when the
    /// game exits before its placement is never answered, like any request
    /// that meets an exiting game: its call fails when the process exit
    /// closes the socket, and no caller is told of a state that never was.
    Waiting {
        ready: Box<dyn FnOnce()>,
        held: Vec<Request>,
    },
    Placed,
}

impl App {
    pub fn new(
        core: Core,
        host: Host,
        saves: Saves,
        wayland: Wayland,
        loop_signal: LoopSignal,
        timing: Timing,
        publisher: Publisher,
    ) -> App {
        App {
            core,
            host,
            saves,
            wayland,
            loop_signal,
            pacing: Pacing::new(timing.fps),
            state: State::Running,
            played: Duration::ZERO,
            running_since: None,
            callback_pending: false,
            exit: None,
            publisher,
            placement: Placement::Placed,
            entered: false,
        }
    }

    /// The play time is the one at the last pause: it is updated on
    /// pauses only.
    fn status(&self) -> Status {
        Status {
            state: self.state,
            play_time: self.played,
            save_error: self.saves.error(),
            picture: self.host.window.settings(),
            vibration: self.host.gamepads.vibration(),
        }
    }

    /// The save writer found out that the saves are, or are no longer, on
    /// the storage. Only `SaveError` is announced: the play time is updated
    /// on pauses.
    pub fn save_health_changed(&self) {
        self.publisher.publish_save_error(self.saves.error());
    }

    /// Ends the loop; the caller writes the save and exits with `exit`.
    pub fn stop(&mut self, exit: Exit) {
        if self.exit.is_none() {
            self.exit = Some(exit);
        }
        self.loop_signal.stop();
    }

    /// Whether the game is ending: the loop must not run, or must end.
    pub fn exiting(&self) -> bool {
        self.exit.is_some()
    }

    pub fn connection_lost(&mut self) {
        self.stop(Exit::WaylandLost);
    }

    /// Acts on what the compositor said.
    fn handle_wayland_events(&mut self) {
        let mut redraw = false;
        while let Some(event) = self.wayland.events.pop() {
            match event {
                Event::Size(width, height) => self.host.window.request_size(width, height),
                Event::Configure(serial) => match self.host.window.configure(serial) {
                    Ok(()) => redraw = true,
                    Err(error) => tracing::error!("cannot resize the game: {error:#}"),
                },
                Event::ScreenChanged => match self.placement {
                    Placement::Waiting { .. } => self.entered = true,
                    // Drawn on the new screen with the next frame.
                    Placement::Placed => redraw = true,
                },
                Event::FrameDone => {
                    self.callback_pending = false;
                    self.display_frame();
                }
            }
        }
        if redraw {
            self.redraw_when_paused();
        }
    }

    /// Reads and handles what the compositor sent.
    pub fn read_wayland(&mut self) {
        if let Err(error) = self.wayland.read() {
            tracing::error!("the compositor connection broke: {error:#}");
            self.connection_lost();
            return;
        }
        self.dispatch_wayland();
    }

    /// Shows the first frame, before anything else is: the game is not
    /// visible to the player until the shell shows it, which it does after
    /// the game is reported ready (`Games::start` returns on `READY=1`, and
    /// the compositor stages a game only when the shell asks for it), so
    /// whatever is committed before that is never seen.
    ///
    /// A game that starts with "Original screen" commits one black buffer, no
    /// game frame yet, to map its toplevel, with no frame callback so that
    /// nothing else is drawn, and returns: nothing is emulated or played, and
    /// the loop runs on, so a stop request is obeyed while the compositor has
    /// not placed the game. When it does, [`App::after_dispatch`] settles the
    /// rendering on that output, draws the first frame the player sees with
    /// it, and runs `ready`.
    pub fn start(&mut self, ready: impl FnOnce() + 'static) {
        if self.host.window.settings().picture == Picture::Original {
            self.placement = Placement::Waiting {
                ready: Box::new(ready),
                held: Vec::new(),
            };
            self.present(false);
            tracing::info!("waiting for the compositor to place the game");
            // EGL may have read the answer while the buffer was presented.
            self.after_dispatch();
        } else {
            self.running_since = Some(Instant::now());
            self.emulate();
            self.present(true);
            if self.exit.is_none() {
                ready();
            }
        }
    }

    /// The compositor placed the game on an output: shows the first frame,
    /// settled on that output, reports the game ready and serves the requests
    /// that waited.
    fn placed(&mut self) {
        let Placement::Waiting { ready, held } =
            std::mem::replace(&mut self.placement, Placement::Placed)
        else {
            return;
        };
        if self.exit.is_some() {
            return;
        }
        self.running_since = Some(Instant::now());
        // The first frame gives the settlement the picture to measure.
        self.emulate();
        self.present(true);
        if self.exit.is_some() {
            return;
        }
        ready();
        for request in held {
            self.control(request);
        }
    }

    /// Runs after every dispatch of the loop, before it sleeps: handles
    /// events read by others (EGL reads the connection while it waits for
    /// a buffer), then sends what is queued for the compositor.
    pub fn after_dispatch(&mut self) {
        self.dispatch_wayland();
        if std::mem::take(&mut self.entered) {
            self.placed();
            self.dispatch_wayland();
        }
        if let Err(error) = self.wayland.flush() {
            tracing::error!("the compositor connection broke: {error:#}");
            self.connection_lost();
        }
    }

    /// The compositor made room for the requests that waited.
    pub fn wayland_writable(&mut self) -> PostAction {
        match self.wayland.writable() {
            Ok(true) => PostAction::Continue,
            Ok(false) => PostAction::Remove,
            Err(error) => {
                tracing::error!("the compositor connection broke: {error:#}");
                self.connection_lost();
                PostAction::Remove
            }
        }
    }

    /// Handles queued events until none is left; handling one can queue
    /// more, when presenting makes EGL read the connection.
    fn dispatch_wayland(&mut self) {
        while self.exit.is_none() {
            match self.wayland.dispatch() {
                Ok(0) => return,
                Ok(_) => self.handle_wayland_events(),
                Err(error) => {
                    tracing::error!("the compositor connection broke: {error:#}");
                    self.connection_lost();
                }
            }
        }
    }

    /// Ends the game: commits its media, unloads the core, which may write
    /// files of its own as it goes, and makes those durable too. Returns
    /// why the game ended, if something did end it.
    pub fn finish(self) -> anyhow::Result<Option<Exit>> {
        let App {
            core,
            mut saves,
            exit,
            mut host,
            ..
        } = self;
        // The controllers are told to stop first; the saves never wait on
        // them.
        host.gamepads.set_rumble_held(true);
        if let Err(error) = saves.flush(media(&core)) {
            tracing::error!("cannot write the save before the core unloads: {error:#}");
        }
        drop(core);
        // Tries a failed commit again, so its result is that of every save.
        saves.sync()?;
        drop(host);
        Ok(exit)
    }

    /// Obeys a control request and answers it. Once the engine is exiting,
    /// no request is obeyed and none is answered: a pause must not report
    /// success while the game is ending.
    pub fn control(&mut self, request: Request) {
        if self.exit.is_some() {
            return;
        }
        if let Placement::Waiting { held, .. } = &mut self.placement {
            held.push(request);
            return;
        }
        match request.command() {
            Command::Pause => self.pause(),
            Command::Resume => self.resume(),
            Command::Picture(picture) => {
                self.change_picture(|settings| settings.picture = picture);
            }
            Command::Surround(surround) => {
                self.change_picture(|settings| settings.surround = surround);
            }
            Command::FillScreen(fill_screen) => {
                self.change_picture(|settings| settings.fill_screen = fill_screen);
            }
            Command::Vibration(vibration) => {
                if vibration != self.host.gamepads.vibration() {
                    self.host.gamepads.set_vibration(vibration);
                }
            }
        }
        // A command that made the engine start exiting (a failed present) is
        // not answered either.
        if self.exit.is_none() {
            request.reply(self.status());
        }
    }

    /// Stops between two frames: the current one is always finished. The
    /// game stays paused when its save cannot be made durable; the status
    /// then says why, and pausing again tries again.
    fn pause(&mut self) {
        if self.state == State::Paused {
            self.write_save_at_pause();
            return;
        }
        self.state = State::Paused;
        if let Some(since) = self.running_since.take() {
            self.played += since.elapsed();
        }
        self.host.gamepads.set_rumble_held(true);
        if let Err(error) = self.host.audio.pause() {
            tracing::error!("cannot pause the audio: {error:#}");
        }
        self.write_save_at_pause();
        tracing::info!("paused");
    }

    fn write_save_at_pause(&mut self) {
        if let Err(error) = self.saves.flush(media(&self.core)) {
            tracing::error!("cannot write the save at pause: {error:#}");
        }
    }

    fn resume(&mut self) {
        if self.state == State::Running {
            return;
        }
        self.state = State::Running;
        self.running_since = Some(Instant::now());
        self.pacing.restart();
        self.host.gamepads.set_rumble_held(false);
        if let Err(error) = self.host.audio.resume() {
            tracing::error!("cannot resume the audio: {error:#}");
        }
        tracing::info!("resumed");
        // A callback still in flight from before the pause drives the next
        // frame; otherwise nothing would.
        if !self.callback_pending {
            self.display_frame();
        }
    }

    /// Emulates the frames due and shows the latest.
    fn display_frame(&mut self) {
        if self.state == State::Paused {
            return;
        }
        self.emulate();
        self.present(true);
    }

    /// Runs the frames due.
    fn emulate(&mut self) {
        self.pacing
            .set_refresh_rate(self.wayland.events.refresh_rate());
        for _ in 0..self.pacing.frames_due(Instant::now()) {
            self.core.run(&mut self.host);
            self.host.window.frame_passed();
            self.saves.frame(media(&self.core));
            if let Some(timing) = self.host.timing.take() {
                self.pacing.set_fps(timing.fps);
                self.saves.set_frame_rate(timing.fps);
                self.host.audio.set_source_rate(timing.sample_rate);
            }
        }
        self.host.audio.set_speed(self.pacing.speed());
    }

    /// Shows the latest frame again, without emulating, when the window
    /// changed size while the game is paused: a running game draws the new
    /// size with its next frame.
    fn redraw_when_paused(&mut self) {
        if self.state == State::Paused {
            self.present_again();
        }
    }

    /// Applies a change of the picture settings, and has a frame drawn with
    /// it committed before the request is answered, running or paused.
    /// Settings already in force need no new frame.
    fn change_picture(&mut self, change: impl FnOnce(&mut PictureSettings)) {
        let current = self.host.window.settings();
        let mut settings = current;
        change(&mut settings);
        if settings != current {
            self.host.window.set_settings(settings);
            self.present_again();
        }
    }

    /// Draws the latest frame again, without emulating, and commits it.
    ///
    /// Frame callbacks drive emulation, one at a time: each is requested
    /// with the commit of the frame that follows its predecessor. A frame
    /// committed in between must not request another, or two chains would
    /// run, each on its own and each requesting its successor forever. It
    /// requests one only when none is pending and the game runs, which then
    /// has none to drive it. A paused game needs none: the pending one, if
    /// any, ends with its event, and `resume` starts the chain again when
    /// none is pending. A callback that is pending fires after the compositor
    /// shows this commit or a later one, so it is not lost.
    fn present_again(&mut self) {
        if self.state == State::Paused {
            self.host.window.frame_stays();
        }
        let paced = self.state == State::Running && !self.callback_pending;
        self.present(paced);
    }

    /// Draws the latest frame and commits it. A placed game with "Original
    /// screen" first settles it on the screen it is shown on now, which does
    /// nothing while that is the screen it settled on: a game moved to
    /// another output is settled again at its next frame, whatever order the
    /// compositor told it in.
    fn present(&mut self, paced: bool) {
        if matches!(self.placement, Placement::Placed)
            && self.host.window.settings().picture == Picture::Original
        {
            self.host.window.settle(self.wayland.events.screen());
        }
        match self.host.window.present(&self.wayland.handle(), paced) {
            Ok(()) => self.callback_pending |= paced,
            Err(error) => {
                // A swap fails when the connection broke under it, or when
                // the GPU did.
                if self.wayland.flush().is_err() {
                    tracing::error!("cannot present, the compositor is gone: {error:#}");
                    self.stop(Exit::WaylandLost);
                } else {
                    tracing::error!("cannot present: {error:#}");
                    self.stop(Exit::Gpu);
                }
            }
        }
    }
}

/// The memory media of the game, as the core holds them now.
pub fn media(core: &Core) -> Media<'_> {
    Media {
        save_ram: core.memory(Memory::SaveRam),
        rtc: core.memory(Memory::Rtc),
    }
}
