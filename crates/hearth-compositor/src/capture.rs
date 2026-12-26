//! Captures of the picture of the open game, for the programs that send it to
//! another screen or keep it (`hearth-capture-v1.xml`).
//!
//! A session follows one game. Its picture is drawn on its own from the
//! windows of the game, to a buffer of the client, after the outputs were
//! drawn: what they show, and how, does not depend on it. Nothing is drawn
//! while no client waits for a picture, nor for one that would show nothing
//! new. The GPU is never waited for: a picture is announced when its fence is
//! signalled.

use std::sync::Arc;
use std::time::Duration;

use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::Buffer as _;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{Color32F, ImportAll, ImportMem, Renderer};
use smithay::output::Output;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{Interest, Mode, PostAction};
use smithay::reexports::rustix::fs::Dev;
use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::ext_image_copy_capture_frame_v1::{
    ExtImageCopyCaptureFrameV1, FailureReason,
};
use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::ext_image_copy_capture_session_v1::ExtImageCopyCaptureSessionV1;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::utils::{Logical, Physical, Rectangle, Size, Transform};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::shm::with_buffer_contents;

use crate::backend::{Backend, Readback};
use crate::capture_protocol::{self, FrameData, FrameState};
use crate::scene::OutputRenderElements;
use crate::state::{Hearth, State, logical_size};

/// The format of the pictures in shared memory, which every client has.
pub const SHM_FORMAT: wl_shm::Format = wl_shm::Format::Xrgb8888;

/// How often a fence that cannot be polled is looked at.
const FENCE_POLL: Duration = Duration::from_millis(1);

/// What a client captures, as `hearth_capture_v1` creates it.
#[derive(Debug, Clone)]
pub struct Source {
    /// The game that was open then, if one was.
    pub game: Option<String>,
    /// None for that of the primary output.
    pub size: Option<Size<i32, Logical>>,
}

/// The buffers of a GPU that the backend draws pictures to.
#[derive(Debug)]
pub struct GpuBuffers {
    pub device: Dev,
    pub formats: FormatSet,
}

/// What a session has told of the buffers it takes.
#[derive(Debug, Clone)]
struct Constraints {
    size: Size<i32, Logical>,
    gpu: Option<Arc<GpuBuffers>>,
}

impl Constraints {
    fn is(&self, other: &Constraints) -> bool {
        self.size == other.size
            && match (&self.gpu, &other.gpu) {
                (Some(gpu), Some(other)) => Arc::ptr_eq(gpu, other),
                (None, None) => true,
                _ => false,
            }
    }

    fn fits(&self, buffer: &WlBuffer) -> bool {
        if let Ok(dmabuf) = get_dmabuf(buffer) {
            let size = dmabuf.size();
            return (size.w, size.h) == (self.size.w, self.size.h)
                && self
                    .gpu
                    .as_ref()
                    .is_some_and(|gpu| gpu.formats.contains(&dmabuf.format()));
        }
        with_buffer_contents(buffer, |_, _, data| {
            (data.width, data.height) == (self.size.w, self.size.h) && data.format == SHM_FORMAT
        })
        .unwrap_or(false)
    }
}

/// A capture session.
#[derive(Debug)]
struct Session {
    object: ExtImageCopyCaptureSessionV1,
    source: Source,
    constraints: Option<Constraints>,
    stopped: bool,
    /// What changes in the picture from one capture to the next.
    tracker: OutputDamageTracker,
    /// Whether it has given a picture.
    has_given: bool,
    /// The frame object that exists, if any.
    frame: Option<ExtImageCopyCaptureFrameV1>,
}

impl Session {
    /// The capture that waits for a picture: its frame and its buffer.
    fn waiting(&self) -> Option<(&ExtImageCopyCaptureFrameV1, WlBuffer)> {
        let frame = self.frame.as_ref()?;
        match &*frame.data::<FrameData>()?.state() {
            FrameState::Waiting(buffer) => Some((frame, buffer.clone())),
            _ => None,
        }
    }

    fn fail_waiting(&self, reason: FailureReason) {
        if let Some((frame, _)) = self.waiting() {
            capture_protocol::fail(frame, reason);
        }
    }

    fn stop(&mut self) {
        self.stopped = true;
        self.fail_waiting(FailureReason::Stopped);
        self.object.stopped();
    }

    /// Forgets what was drawn, so that the next picture is a new one.
    fn restart(&mut self) {
        let size = self.constraints.as_ref().map(|c| c.size);
        self.tracker = tracker(size.unwrap_or_default());
    }
}

fn tracker(size: Size<i32, Logical>) -> OutputDamageTracker {
    OutputDamageTracker::new(size.to_physical(1), 1.0, Transform::Normal)
}

/// The capture sessions of every client.
#[derive(Debug, Default)]
pub struct Captures {
    sessions: Vec<Session>,
}

impl Captures {
    pub fn add(&mut self, object: ExtImageCopyCaptureSessionV1, source: Source) {
        self.sessions.push(Session {
            object,
            source,
            constraints: None,
            stopped: false,
            tracker: tracker(Size::default()),
            has_given: false,
            frame: None,
        });
    }

    /// Forgets a session that the client destroyed. A picture under way still
    /// comes; one that is waited for does not.
    pub fn remove(&mut self, object: &ExtImageCopyCaptureSessionV1) {
        if let Some(index) = self.sessions.iter().position(|s| s.object == *object) {
            let session = self.sessions.swap_remove(index);
            session.fail_waiting(FailureReason::Stopped);
        }
    }

    fn session_mut(&mut self, object: &ExtImageCopyCaptureSessionV1) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|s| s.object == *object)
    }

    /// Whether the session `object` has a frame object already.
    pub fn has_frame(&self, object: &ExtImageCopyCaptureSessionV1) -> bool {
        self.sessions
            .iter()
            .any(|s| s.object == *object && s.frame.is_some())
    }

    pub fn add_frame(
        &mut self,
        session: &ExtImageCopyCaptureSessionV1,
        frame: ExtImageCopyCaptureFrameV1,
    ) {
        if let Some(session) = self.session_mut(session) {
            session.frame = Some(frame);
        }
    }

    pub fn remove_frame(&mut self, frame: &ExtImageCopyCaptureFrameV1) {
        for session in &mut self.sessions {
            session.frame.take_if(|f| f == frame);
        }
    }

    /// Stops the sessions whose game is gone, and tells the others of the
    /// buffers they take when these are not the same any more. Runs after
    /// every dispatch.
    pub fn follow(&mut self, hearth: &Hearth, backend: &Backend) {
        for session in self.sessions.iter_mut().filter(|s| !s.stopped) {
            let game = session.source.game.as_ref();
            if !game.is_some_and(|id| hearth.games.contains_key(id)) {
                session.stop();
                continue;
            }
            // Without an output, there is none to tell.
            let size = session
                .source
                .size
                .or_else(|| hearth.primary_output().map(logical_size));
            let Some(size) = size else {
                continue;
            };
            let constraints = Constraints {
                size,
                gpu: backend.capture_buffers(),
            };
            if session
                .constraints
                .as_ref()
                .is_some_and(|told| told.is(&constraints))
            {
                continue;
            }
            capture_protocol::send_constraints(
                &session.object,
                constraints.size,
                constraints.gpu.as_deref(),
            );
            if let Some((frame, buffer)) = session.waiting()
                && !constraints.fits(&buffer)
            {
                capture_protocol::fail(frame, FailureReason::BufferConstraints);
            }
            session.constraints = Some(constraints);
            session.restart();
        }
    }
}

/// How a picture asked of the backend comes.
pub enum Drawn {
    /// It would show nothing new.
    Nothing,
    /// It is in the buffer.
    Finished {
        damage: Vec<Rectangle<i32, Physical>>,
    },
    /// It is once the GPU has reached `fence` and, for shared memory, what it
    /// drew is read back.
    Underway {
        damage: Vec<Rectangle<i32, Physical>>,
        fence: SyncPoint,
        readback: Option<Readback>,
    },
}

/// A picture that the GPU is drawing.
struct Underway {
    session: ExtImageCopyCaptureSessionV1,
    frame: ExtImageCopyCaptureFrameV1,
    buffer: WlBuffer,
    damage: Vec<Rectangle<i32, Physical>>,
    time: Duration,
    readback: Option<Readback>,
}

impl State {
    /// Answers the captures that waited for one of the outputs `drawn` to show
    /// their game, or for nothing.
    pub fn outputs_drawn(&mut self, drawn: &[Output]) {
        let waiting: Vec<_> = self
            .captures
            .sessions
            .iter()
            .filter(|s| s.waiting().is_some())
            .map(|s| s.object.clone())
            .collect();
        for session in &waiting {
            self.give_picture(session, drawn);
        }
    }

    /// Answers the capture that `session` has just been asked for, if it has
    /// something to give.
    pub fn capture_asked(&mut self, session: &ExtImageCopyCaptureSessionV1) {
        let Some(asked) = self.captures.session_mut(session) else {
            return;
        };
        if asked.stopped {
            asked.fail_waiting(FailureReason::Stopped);
            return;
        }
        let fits = asked.waiting().is_some_and(|(_, buffer)| {
            asked
                .constraints
                .as_ref()
                .is_some_and(|constraints| constraints.fits(&buffer))
        });
        if fits {
            self.give_picture(session, &[]);
        } else {
            asked.fail_waiting(FailureReason::BufferConstraints);
        }
    }

    /// Draws the picture that `session` waits for, now that `drawn` are, when
    /// the outputs show one that it has not given.
    fn give_picture(&mut self, object: &ExtImageCopyCaptureSessionV1, drawn: &[Output]) {
        let State {
            hearth,
            backend,
            captures,
        } = self;
        let Some(session) = captures.session_mut(object) else {
            return;
        };
        let (Some((frame, buffer)), Some(game), Some(constraints)) = (
            session.waiting(),
            &session.source.game,
            &session.constraints,
        ) else {
            return;
        };
        let frame = frame.clone();
        let shown: Vec<&Output> = hearth
            .outputs()
            .filter(|output| backend.is_active() && hearth.shows_game(output, game))
            .collect();
        let is_due = if shown.is_empty() {
            // Hidden: the last picture, once.
            !session.has_given
        } else {
            // What an output is about to draw comes with it.
            shown.iter().any(|output| drawn.contains(output))
                || !shown.iter().any(|output| hearth.is_redraw_queued(output))
        };
        if !is_due {
            return;
        }
        let time = shown.iter().map(|output| hearth.due(output)).max();
        let time = time.unwrap_or_else(|| hearth.clock.now().into());

        let picture = Request {
            game,
            size: constraints.size,
            tracker: &mut session.tracker,
        };
        let (damage, fence, readback) = match backend.capture(hearth, picture, &buffer) {
            Ok(Drawn::Nothing) => return,
            Ok(Drawn::Finished { damage }) => (damage, None, None),
            Ok(Drawn::Underway {
                damage,
                fence,
                readback,
            }) => (damage, Some(fence), readback),
            Err(error) => {
                tracing::error!("cannot capture the game: {error:#}");
                session.restart();
                // The buffer may be one that this GPU does not draw to.
                let reason = if get_dmabuf(&buffer).is_ok() {
                    FailureReason::BufferConstraints
                } else {
                    FailureReason::Unknown
                };
                capture_protocol::fail(&frame, reason);
                return;
            }
        };
        session.has_given = true;
        let underway = Underway {
            session: object.clone(),
            frame,
            buffer,
            damage,
            time,
            readback,
        };
        match fence {
            Some(fence) => {
                capture_protocol::take(&underway.frame);
                self.finish_after(&fence, underway);
            }
            None => self.finish(underway),
        }
    }

    /// Finishes `underway` once `fence` is signalled, without waiting for it.
    fn finish_after(&mut self, fence: &SyncPoint, underway: Underway) {
        let mut underway = Some(underway);
        let mut finish = move |state: &mut State| {
            if let Some(underway) = underway.take() {
                state.finish(underway);
            }
        };
        let loop_handle = &self.hearth.loop_handle;
        let inserted = if let Some(fd) = fence.export() {
            let source = Generic::new(fd, Interest::READ, Mode::Level);
            loop_handle
                .insert_source(source, move |_, _, state| {
                    finish(state);
                    Ok(PostAction::Remove)
                })
                .map_err(|e| e.error)
        } else {
            let fence = fence.clone();
            loop_handle
                .insert_source(Timer::immediate(), move |_, _, state| {
                    if !fence.is_reached() {
                        return TimeoutAction::ToDuration(FENCE_POLL);
                    }
                    finish(state);
                    TimeoutAction::Drop
                })
                .map_err(|e| e.error)
        };
        if let Err(error) = inserted {
            tracing::error!(%error, "cannot follow the fence of a capture");
        }
    }

    /// Announces a picture that the GPU has drawn, copied to shared memory if
    /// that is where it goes.
    fn finish(&mut self, underway: Underway) {
        if !underway.frame.is_alive() {
            return;
        }
        if let Some(readback) = underway.readback
            && let Err(error) = self.backend.read_back(&readback, &underway.buffer)
        {
            tracing::error!("cannot read a capture back: {error:#}");
            if let Some(session) = self.captures.session_mut(&underway.session) {
                session.restart();
            }
            capture_protocol::fail(&underway.frame, FailureReason::Unknown);
            return;
        }
        capture_protocol::send_ready(&underway.frame, &underway.damage, underway.time);
    }
}

/// A picture asked of the backend.
pub struct Request<'a> {
    /// The instance id of the game.
    pub game: &'a str,
    pub size: Size<i32, Logical>,
    /// What changed since the last picture of its session.
    pub tracker: &'a mut OutputDamageTracker,
}

impl Request<'_> {
    /// What of the picture that `elements` make is not as in the last one;
    /// None if nothing is, or if the game shows no window.
    pub fn damage<R>(
        &mut self,
        elements: &[OutputRenderElements<R>],
    ) -> anyhow::Result<Option<Vec<Rectangle<i32, Physical>>>>
    where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Clone + 'static,
    {
        if elements.is_empty() {
            return Ok(None);
        }
        let (damage, _) = self.tracker.damage_output(1, elements)?;
        Ok(damage.cloned())
    }

    /// Draws the picture that `elements` make, on black, over all of `target`.
    pub fn draw<R>(
        &mut self,
        renderer: &mut R,
        target: &mut R::Framebuffer<'_>,
        elements: &[OutputRenderElements<R>],
    ) -> anyhow::Result<SyncPoint>
    where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Clone + 'static,
        R::Error: Send + Sync + 'static,
    {
        // At age 0, whatever the target held is drawn over.
        let drawn = self
            .tracker
            .render_output(renderer, target, 0, elements, Color32F::BLACK)?;
        Ok(drawn.sync)
    }
}
