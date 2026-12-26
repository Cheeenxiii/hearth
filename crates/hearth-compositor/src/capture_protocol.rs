//! `hearth_capture_v1`, which creates sources of pictures of the open game,
//! and `ext-image-copy-capture-v1`, with which the capture clients copy them.
//!
//! Smithay has no support for the second. `capture.rs` decides when a picture
//! is drawn and has it drawn.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use smithay::reexports::wayland_protocols::ext::image_capture_source::v1::server::ext_image_capture_source_v1::{
    self, ExtImageCaptureSourceV1,
};
use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::ext_image_copy_capture_cursor_session_v1::{
    self, ExtImageCopyCaptureCursorSessionV1,
};
use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::ext_image_copy_capture_frame_v1::{
    self, ExtImageCopyCaptureFrameV1, FailureReason,
};
use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::ext_image_copy_capture_manager_v1::{
    self, ExtImageCopyCaptureManagerV1,
};
use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::ext_image_copy_capture_session_v1::{
    self, ExtImageCopyCaptureSessionV1,
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_output;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};
use smithay::utils::{Logical, Physical, Rectangle, Size};

use crate::capture::{GpuBuffers, SHM_FORMAT, Source};
use crate::protocols::hearth_capture::hearth_capture_v1::{self, HearthCaptureV1};
use crate::state::State;

const VERSION: u32 = 1;

/// The longest side of a picture, which every GPU that Hearth runs on draws.
const MAX_SIDE: u32 = 8192;

/// Creates the globals on the display of the capture clients.
pub fn create_globals(display: &DisplayHandle) {
    display.create_global::<State, HearthCaptureV1, ()>(VERSION, ());
    display.create_global::<State, ExtImageCopyCaptureManagerV1, ()>(VERSION, ());
}

/// Data of a frame object.
#[derive(Debug)]
pub struct FrameData {
    session: ExtImageCopyCaptureSessionV1,
    state: Mutex<FrameState>,
}

/// How far a frame object is.
#[derive(Debug)]
pub enum FrameState {
    /// Its capture has not been asked for. It has a buffer once the client
    /// attached one.
    Idle(Option<WlBuffer>),
    /// It waits for a picture to put in the buffer.
    Waiting(WlBuffer),
    /// The picture is being drawn, or the client was told how it ended.
    Taken,
}

impl FrameData {
    pub fn state(&self) -> MutexGuard<'_, FrameState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Records that the picture of `frame` is being drawn.
pub fn take(frame: &ExtImageCopyCaptureFrameV1) {
    if let Some(data) = frame.data::<FrameData>() {
        *data.state() = FrameState::Taken;
    }
}

/// Tells that no picture comes for `frame`.
pub fn fail(frame: &ExtImageCopyCaptureFrameV1, reason: FailureReason) {
    take(frame);
    frame.failed(reason);
}

/// Tells that the picture of `frame` is in its buffer. `damage` is what is new
/// in it, and `time` when an output shows it, on `CLOCK_MONOTONIC`.
pub fn send_ready(
    frame: &ExtImageCopyCaptureFrameV1,
    damage: &[Rectangle<i32, Physical>],
    time: Duration,
) {
    frame.transform(wl_output::Transform::Normal);
    for Rectangle { loc, size } in damage {
        frame.damage(loc.x, loc.y, size.w, size.h);
    }
    let seconds = time.as_secs();
    frame.presentation_time((seconds >> 32) as u32, seconds as u32, time.subsec_nanos());
    frame.ready();
}

/// Tells the client of `session` the buffers to use from now on.
pub fn send_constraints(
    session: &ExtImageCopyCaptureSessionV1,
    size: Size<i32, Logical>,
    gpu: Option<&GpuBuffers>,
) {
    session.buffer_size(size.w.unsigned_abs(), size.h.unsigned_abs());
    session.shm_format(SHM_FORMAT);
    if let Some(gpu) = gpu {
        session.dmabuf_device(gpu.device.to_ne_bytes().to_vec());
        let mut modifiers: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
        for format in gpu.formats.iter() {
            let bytes = u64::from(format.modifier).to_ne_bytes();
            modifiers
                .entry(format.code as u32)
                .or_default()
                .extend(bytes);
        }
        for (format, modifiers) in modifiers {
            session.dmabuf_format(format, modifiers);
        }
    }
    session.done();
}

impl GlobalDispatch<HearthCaptureV1, ()> for State {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<HearthCaptureV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<HearthCaptureV1, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        capture: &HearthCaptureV1,
        request: hearth_capture_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            hearth_capture_v1::Request::Destroy => {}
            hearth_capture_v1::Request::CreateGameSource {
                source,
                width,
                height,
            } => {
                let sides = 1..=MAX_SIDE;
                let size = (sides.contains(&width) && sides.contains(&height))
                    .then(|| Size::from((width as i32, height as i32)));
                data_init.init(
                    source,
                    Source {
                        game: state.hearth.open_game().map(str::to_owned),
                        size,
                    },
                );
                if size.is_none() && (width, height) != (0, 0) {
                    capture.post_error(
                        hearth_capture_v1::Error::InvalidSize,
                        format!("no picture has {width}x{height} pixels"),
                    );
                }
            }
        }
    }
}

impl Dispatch<ExtImageCaptureSourceV1, Source> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _source: &ExtImageCaptureSourceV1,
        _request: ext_image_capture_source_v1::Request,
        _data: &Source,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}

impl GlobalDispatch<ExtImageCopyCaptureManagerV1, ()> for State {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ExtImageCopyCaptureManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ExtImageCopyCaptureManagerV1, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        manager: &ExtImageCopyCaptureManagerV1,
        request: ext_image_copy_capture_manager_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            ext_image_copy_capture_manager_v1::Request::CreateSession {
                session,
                source,
                options,
            } => {
                let session = data_init.init(session, ());
                // There is no cursor to paint.
                if let WEnum::Unknown(options) = options {
                    manager.post_error(
                        ext_image_copy_capture_manager_v1::Error::InvalidOption,
                        format!("unknown options {options:#x}"),
                    );
                    return;
                }
                if let Some(source) = source.data::<Source>() {
                    state.captures.add(session, source.clone());
                }
            }
            ext_image_copy_capture_manager_v1::Request::CreatePointerCursorSession {
                session,
                ..
            } => {
                data_init.init(session, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        session: &ExtImageCopyCaptureSessionV1,
        request: ext_image_copy_capture_session_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let ext_image_copy_capture_session_v1::Request::CreateFrame { frame } = request {
            let frame = data_init.init(
                frame,
                FrameData {
                    session: session.clone(),
                    state: Mutex::new(FrameState::Idle(None)),
                },
            );
            if state.captures.has_frame(session) {
                session.post_error(
                    ext_image_copy_capture_session_v1::Error::DuplicateFrame,
                    "the session has a frame that was not destroyed",
                );
                return;
            }
            state.captures.add_frame(session, frame);
        }
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        session: &ExtImageCopyCaptureSessionV1,
        _data: &(),
    ) {
        state.captures.remove(session);
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, FrameData> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        frame: &ExtImageCopyCaptureFrameV1,
        request: ext_image_copy_capture_frame_v1::Request,
        data: &FrameData,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        use ext_image_copy_capture_frame_v1::{Error, Request};
        if matches!(request, Request::Destroy) {
            return;
        }
        let mut progress = data.state();
        let FrameState::Idle(attached) = &mut *progress else {
            frame.post_error(Error::AlreadyCaptured, "the capture was asked for already");
            return;
        };
        match request {
            Request::AttachBuffer { buffer } => *attached = Some(buffer),
            // Every picture is drawn whole.
            Request::DamageBuffer {
                x,
                y,
                width,
                height,
            } => {
                if x < 0 || y < 0 || width <= 0 || height <= 0 {
                    frame.post_error(
                        Error::InvalidBufferDamage,
                        format!("no damage is at {x}, {y} of {width}x{height}"),
                    );
                }
            }
            Request::Capture => {
                let Some(buffer) = attached.take() else {
                    frame.post_error(Error::NoBuffer, "no buffer was attached");
                    return;
                };
                *progress = FrameState::Waiting(buffer);
                drop(progress);
                if data.session.is_alive() {
                    state.capture_asked(&data.session);
                } else {
                    fail(frame, FailureReason::Stopped);
                }
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        frame: &ExtImageCopyCaptureFrameV1,
        _data: &FrameData,
    ) {
        state.captures.remove_frame(frame);
    }
}

/// The session of the cursor of a pointer: a capture client cannot have one,
/// as it sees no seat, and the console no cursor.
impl Dispatch<ExtImageCopyCaptureCursorSessionV1, ()> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _cursor: &ExtImageCopyCaptureCursorSessionV1,
        request: ext_image_copy_capture_cursor_session_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let ext_image_copy_capture_cursor_session_v1::Request::GetCaptureSession { session } =
            request
        {
            data_init.init(session, ()).stopped();
        }
    }
}
