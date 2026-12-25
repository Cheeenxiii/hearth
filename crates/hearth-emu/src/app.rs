//! The game host's main thread: emulation, presentation and control.

use std::ffi::c_uint;
use std::time::{Duration, Instant, SystemTime};

use calloop::{LoopSignal, PostAction};
use hearth_engine::control::{Command, Publisher, Request, State, Status};
use hearth_engine::{DiscStatus, Picture, PictureSettings};

use crate::achievements::Achievements;
use crate::audio::Audio;
use crate::discs::{self, Changer};
use crate::input::{Gamepads, Motor};
use crate::levels::{Adjustment, Measured};
use crate::libretro::{self, Core, Frame, Frontend, Geometry, Memory, RumbleEffect, Timing};
use crate::pacing::Pacing;
use crate::save::{Media, Saves};
use crate::touch::TouchScreen;
use crate::video::{CoreContext, Screens, TOUCH_SCREEN};
use crate::wayland::{Event, Touch, Wayland};

/// The player who holds the stylus: consoles with a touch screen have one.
const STYLUS_PORT: usize = 0;

/// How the process ends; the statuses of `protocols/engine-manifest.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// The player closed the game, or the game turned its console off; the
    /// save is written.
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
    pub screens: Screens,
    pub audio: Audio,
    pub gamepads: Gamepads,
    /// The console's touch screen, if it has one.
    touch_screen: Option<TouchScreen>,
    /// Timing the core changed during the frame, applied after it.
    timing: Option<Timing>,
    /// The console was turned off during the frame.
    powered_off: bool,
    /// The last video error, logged once per kind.
    video_error: Option<String>,
}

impl Host {
    pub fn new(
        screens: Screens,
        audio: Audio,
        gamepads: Gamepads,
        touch_screen: Option<TouchScreen>,
    ) -> Host {
        Host {
            screens,
            audio,
            gamepads,
            touch_screen,
            timing: None,
            powered_off: false,
            video_error: None,
        }
    }

    /// Takes what a finger does to the console's touch screen.
    fn touch(&mut self, touch: Touch) {
        let Some(touch_screen) = &mut self.touch_screen else {
            return;
        };
        match touch {
            Touch::Down { screen, id, x, y } => {
                // Beside the picture is beside the console's screen.
                if let Some((x, y)) = self.screens.touch_point(screen, x, y)
                    && (0.0..1.0).contains(&x)
                    && (0.0..1.0).contains(&y)
                {
                    touch_screen.down(id, (x, y));
                }
            }
            Touch::Motion { id, x, y } => {
                if let Some(at) = self.screens.touch_point(TOUCH_SCREEN, x, y) {
                    touch_screen.motion(id, at);
                }
            }
            Touch::Up { id } => touch_screen.up(id),
            Touch::Cancel => touch_screen.cancel(),
        }
    }

    /// Moves the stylus for a frame of the game that lasts `period`, before
    /// the core reads where it touches.
    fn move_stylus(&mut self, period: Duration) {
        if let Some(touch_screen) = &mut self.touch_screen
            && touch_screen.has_stylus()
        {
            self.gamepads.poll();
            touch_screen.move_stylus(self.gamepads.pad(STYLUS_PORT), period);
        }
    }

    fn frame_passed(&mut self) {
        self.screens.frame_passed();
        if let Some(touch_screen) = &mut self.touch_screen {
            touch_screen.frame_passed();
        }
    }

    /// What the console's touch screen feels, as a libretro pointer over the
    /// core's whole picture.
    fn pointer(&self, index: c_uint, id: c_uint) -> i16 {
        let Some(touch_screen) = self.touch_screen.as_ref().filter(|_| index == 0) else {
            return 0;
        };
        let (at, touched) = touch_screen.state();
        let (x, y) = self.screens.pointer(at);
        match id {
            libretro::DEVICE_ID_POINTER_X => x,
            libretro::DEVICE_ID_POINTER_Y => y,
            libretro::DEVICE_ID_POINTER_PRESSED | libretro::DEVICE_ID_POINTER_COUNT => {
                i16::from(touched)
            }
            _ => 0,
        }
    }

    /// Records whether the latest frame reached the windows, and logs a new
    /// error.
    fn shown(&mut self, result: anyhow::Result<()>) {
        match result {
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
}

impl Frontend for Host {
    fn video_frame(&mut self, frame: Option<Frame<'_>>) {
        let Some(frame) = frame else { return };
        let uploaded = self.screens.upload(&frame);
        self.shown(uploaded);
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
        let stylus_has_stick = |port| {
            port == STYLUS_PORT
                && self
                    .touch_screen
                    .as_ref()
                    .is_some_and(TouchScreen::takes_stick)
        };
        // The low byte is the device type; the rest names a subclass.
        match device & 0xff {
            libretro::DEVICE_JOYPAD if id == libretro::DEVICE_ID_JOYPAD_MASK => {
                i16::from_ne_bytes(pad.buttons.to_ne_bytes())
            }
            libretro::DEVICE_JOYPAD if id < 16 => i16::from(pad.buttons >> id & 1 == 1),
            libretro::DEVICE_ANALOG => {
                let stick = match index {
                    libretro::DEVICE_INDEX_ANALOG_LEFT => pad.left,
                    libretro::DEVICE_INDEX_ANALOG_RIGHT if stylus_has_stick(port) => return 0,
                    libretro::DEVICE_INDEX_ANALOG_RIGHT => pad.right,
                    _ => return 0,
                };
                match id {
                    libretro::DEVICE_ID_ANALOG_X => stick.x,
                    libretro::DEVICE_ID_ANALOG_Y => stick.y,
                    _ => 0,
                }
            }
            libretro::DEVICE_POINTER if port == 0 => self.pointer(index, id),
            _ => 0,
        }
    }

    fn geometry_changed(&mut self, geometry: Geometry) {
        self.screens.set_geometry(geometry);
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

    fn powered_off(&mut self) {
        self.powered_off = true;
    }
}

/// The console the game runs on.
pub struct Console {
    core: Core,
    changer: Changer,
    achievements: Option<Achievements>,
}

impl Console {
    /// `core` with its game, of the discs in `set`, and what is watched in it.
    pub fn new(mut core: Core, set: discs::Set, achievements: Option<Achievements>) -> Console {
        let changer = Changer::new(set, discs::status(&mut core));
        Console {
            core,
            changer,
            achievements,
        }
    }

    /// The achievements that the frame just run unlocked.
    fn unlocked(&mut self) -> Vec<u32> {
        let Some(achievements) = &mut self.achievements else {
            return Vec::new();
        };
        match self.core.console_memory(achievements.console) {
            Some(memory) => achievements.frame(memory),
            None => Vec::new(),
        }
    }

    pub fn discs(&self) -> DiscStatus {
        self.changer.status()
    }

    /// The media of the game, as the console holds them now.
    pub fn media(&self) -> Media<'_> {
        Media {
            save_ram: self.core.memory(Memory::SaveRam),
            rtc: self.core.memory(Memory::Rtc),
            disc: self.changer.path().map(str::as_bytes),
        }
    }
}

pub struct App {
    // Dropped before the windows of `host`: see `start_hardware`.
    console: Console,
    host: Host,
    saves: Saves,
    wayland: Wayland,
    loop_signal: LoopSignal,
    pacing: Pacing,
    adjustment: Adjustment,
    state: State,
    /// Time the game ran before the current run.
    played: Duration,
    running_since: Option<Instant>,
    /// A frame callback has been requested and not delivered yet.
    callback_pending: bool,
    exit: Option<Exit>,
    publisher: Publisher,
    placement: Placement,
    /// The compositor placed every screen of the game on an output, and the
    /// game has not been started there yet.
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
        mut console: Console,
        host: Host,
        saves: Saves,
        wayland: Wayland,
        loop_signal: LoopSignal,
        adjustment: Adjustment,
        publisher: Publisher,
    ) -> App {
        let (_, timing) = console.core.av_info();
        App {
            console,
            host,
            saves,
            wayland,
            loop_signal,
            pacing: Pacing::new(timing.fps),
            adjustment,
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

    /// Gives a core that draws with the GPU its rendering context. The game
    /// owns the core and the windows by now, and drops the core first: its
    /// context shares the display and the objects of theirs.
    pub fn start_hardware(&mut self) -> anyhow::Result<()> {
        let Some(version) = self.console.core.hardware_version() else {
            return Ok(());
        };
        let (geometry, _) = self.console.core.av_info();
        let context = CoreContext::new(version, (geometry.max_width, geometry.max_height))?;
        self.console
            .core
            .start_hardware(Box::new(context), &mut self.host)?;
        tracing::info!("the core draws with the GPU");
        Ok(())
    }

    /// The play time is the one at the last pause: it is updated on
    /// pauses only.
    fn status(&self) -> Status {
        Status {
            state: self.state,
            play_time: self.played,
            save_error: self.saves.error(),
            picture: self.host.screens.settings(),
            vibration: self.host.gamepads.vibration(),
            discs: self.console.discs(),
            speed: self.adjustment.speed(),
            console_busy: self.adjustment.console_busy(),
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
                Event::Size {
                    screen,
                    width,
                    height,
                } => self.host.screens.request_size(screen, width, height),
                Event::Configure { screen, serial } => {
                    match self.host.screens.configure(screen, serial) {
                        Ok(()) => redraw = true,
                        Err(error) => tracing::error!("cannot resize the game: {error:#}"),
                    }
                }
                Event::ScreenChanged => match self.placement {
                    Placement::Waiting { .. } => self.entered = self.wayland.events.placed(),
                    // Drawn on the new screen with the next frame.
                    Placement::Placed => redraw = true,
                },
                Event::FrameDone => {
                    self.callback_pending = false;
                    self.display_frame();
                }
                Event::Touch(touch) => self.host.touch(touch),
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
        if self.host.screens.settings().picture == Picture::Original {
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
            console,
            mut saves,
            exit,
            mut host,
            mut adjustment,
            ..
        } = self;
        // The controllers are told to stop first; the saves never wait on
        // them.
        host.gamepads.set_rumble_held(true);
        if let Err(error) = saves.flush(console.media()) {
            tracing::error!("cannot write the save before the core unloads: {error:#}");
        }
        drop(console);
        if exit == Some(Exit::Stopped) {
            adjustment.end();
        } else {
            // The level may be why: the compositor draws with the same GPU.
            adjustment.keep();
        }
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
            Command::Disc(disc) => self.console.changer.choose(disc),
            Command::ConsoleBusy(busy) => self.adjustment.set_console_busy(busy),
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
        if let Some(achievements) = &self.console.achievements {
            self.publisher.publish_progress(achievements.progress());
        }
        self.adjustment.paused();
        tracing::info!("paused");
    }

    fn write_save_at_pause(&mut self) {
        if let Err(error) = self.saves.flush(self.console.media()) {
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
        if let Some(option) = self.adjustment.resumed() {
            self.console.core.change_option(option);
        }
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

    /// Runs the frames due. A game that turns its console off ends as when
    /// the player closes it.
    fn emulate(&mut self) {
        self.pacing
            .set_refresh_rate(self.wayland.events.refresh_rate());
        let now = Instant::now();
        let due = self.pacing.frames_due(now);
        while let Some(time) = self.console.core.drawing_time() {
            self.adjustment.drew(time);
        }
        let rate = self.pacing.shown_rate();
        match self.adjustment.frames(due, rate, now) {
            Some(Measured::Lower(option)) => self.console.core.change_option(option),
            Some(Measured::Stretch) => self.publisher.publish_speed(self.adjustment.speed()),
            None => {}
        }
        for _ in 0..due {
            self.host.move_stylus(self.pacing.frame_period());
            if self
                .console
                .changer
                .before_frame(&mut self.console.core, self.pacing.frame_period())
            {
                self.publisher.publish_discs(self.console.discs());
            }
            match self.console.core.run(&mut self.host) {
                Ok(Some(frame)) => {
                    let copied = self.host.screens.copy(&frame);
                    self.host.shown(copied);
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::error!("the core cannot draw with the GPU: {error:#}");
                    self.stop(Exit::Gpu);
                    return;
                }
            }
            self.host.frame_passed();
            for achievement in self.console.unlocked() {
                tracing::info!(achievement, "achievement unlocked");
                self.publisher
                    .publish_unlocked(achievement, SystemTime::now());
            }
            self.saves.frame(self.console.media());
            if self.host.powered_off {
                tracing::info!("the game turned the console off");
                self.stop(Exit::Stopped);
                return;
            }
            if let Some(timing) = self.host.timing.take() {
                self.pacing.set_fps(timing.fps);
                self.saves.set_frame_rate(timing.fps);
                self.adjustment.set_period(self.pacing.frame_period());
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
        let current = self.host.screens.settings();
        let mut settings = current;
        change(&mut settings);
        if settings != current {
            self.host.screens.set_settings(settings);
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
            self.host.screens.frame_stays();
        }
        let paced = self.state == State::Running && !self.callback_pending;
        self.present(paced);
    }

    /// Draws the latest frame and commits it. A placed game with "Original
    /// screen" first settles it on the screen it is shown on now, which does
    /// nothing while that is the screen it settled on: a game moved to
    /// another output is settled again at its next frame, whatever order the
    /// compositor told it in. A game that is ending keeps the picture it last
    /// showed: what a core draws once the console is off is not the game's.
    fn present(&mut self, paced: bool) {
        if self.exit.is_some() {
            return;
        }
        if matches!(self.placement, Placement::Placed)
            && self.host.screens.settings().picture == Picture::Original
        {
            let events = &self.wayland.events;
            self.host.screens.settle(|toplevel| events.screen(toplevel));
        }
        let mark = self.host.touch_screen.as_ref().and_then(TouchScreen::mark);
        match self
            .host
            .screens
            .present(&self.wayland.handle(), paced, mark)
        {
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
