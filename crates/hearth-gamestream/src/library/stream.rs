//! The part of the library that streams. It has a single stream at a time, and gives its
//! callbacks nothing that tells whose they are: [`CURRENT`] does.

use std::ffi::{c_char, c_int, c_short, c_uchar, c_ushort, c_void};
use std::mem;
use std::net::IpAddr;
use std::ptr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, TryLockError};

use crate::stream::{Codec, Controller, ControllerState, End, Receiver, Settings};
use crate::{Error, Result};

use super::{Library, c_string};

const VIDEO_FORMAT_H264: c_int = 0x0001;
const VIDEO_FORMAT_H265: c_int = 0x0100;
const VIDEO_FORMAT_AV1_MAIN8: c_int = 0x1000;
/// `AUDIO_CONFIGURATION_STEREO`.
const STEREO: c_int = (0x3 << 16) | (2 << 8) | 0xCA;
const STREAM_CFG_AUTO: c_int = 2;
const COLORSPACE_REC_709: c_int = 1;
const COLOR_RANGE_LIMITED: c_int = 0;
const ENCFLG_ALL: c_int = -1;
/// Fits the Ethernet frame of a home network. The library takes less for a computer elsewhere.
const PACKET_SIZE: c_int = 1392;

/// Where the number is in the capabilities of a decoder: `CAPABILITY_SLICES_PER_FRAME`.
const SLICES_PER_PICTURE: c_int = 24;

const FRAME_TYPE_IDR: c_int = 1;
const DR_OK: c_int = 0;
const DR_NEED_IDR: c_int = -1;
const CONN_STATUS_OKAY: c_int = 0;
const GRACEFUL_TERMINATION: c_int = 0;
const UNEXPECTED_EARLY_TERMINATION: c_int = -102;

#[repr(C)]
struct StreamConfiguration {
    width: c_int,
    height: c_int,
    fps: c_int,
    bitrate: c_int,
    packet_size: c_int,
    streaming_remotely: c_int,
    audio_configuration: c_int,
    supported_video_formats: c_int,
    client_refresh_rate_x100: c_int,
    color_space: c_int,
    color_range: c_int,
    encryption_flags: c_int,
    remote_input_aes_key: [u8; 16],
    remote_input_aes_iv: [u8; 16],
}

#[repr(C)]
struct ServerInformation {
    address: *const c_char,
    app_version: *const c_char,
    gfe_version: *const c_char,
    rtsp_session_url: *const c_char,
    codec_mode_support: c_int,
}

#[repr(C)]
struct Buffer {
    next: *const Buffer,
    data: *const u8,
    length: c_int,
    kind: c_int,
}

#[repr(C)]
struct DecodeUnit {
    frame_number: c_int,
    frame_type: c_int,
    host_processing_latency: u16,
    receive_time_us: u64,
    enqueue_time_us: u64,
    presentation_time_us: u64,
    rtp_timestamp: u32,
    full_length: c_int,
    buffers: *const Buffer,
    hdr_active: bool,
    colorspace: u8,
}

#[repr(C)]
struct VideoCallbacks {
    setup: extern "C" fn(c_int, c_int, c_int, c_int, *mut c_void, c_int) -> c_int,
    start: extern "C" fn(),
    stop: extern "C" fn(),
    cleanup: extern "C" fn(),
    submit_decode_unit: unsafe extern "C" fn(*const DecodeUnit) -> c_int,
    capabilities: c_int,
}

#[repr(C)]
struct AudioCallbacks {
    init: extern "C" fn(c_int, *const c_void, *mut c_void, c_int) -> c_int,
    start: extern "C" fn(),
    stop: extern "C" fn(),
    cleanup: extern "C" fn(),
    decode_and_play_sample: unsafe extern "C" fn(*const u8, c_int),
    capabilities: c_int,
}

/// The library writes a function that does nothing in place of those that are left out.
#[repr(C)]
struct ConnectionCallbacks {
    stage_starting: Option<extern "C" fn(c_int)>,
    stage_complete: Option<extern "C" fn(c_int)>,
    stage_failed: Option<extern "C" fn(c_int, c_int)>,
    connection_started: Option<extern "C" fn()>,
    connection_terminated: Option<extern "C" fn(c_int)>,
    rumble: Option<extern "C" fn(c_ushort, c_ushort, c_ushort)>,
    connection_status_update: Option<extern "C" fn(c_int)>,
    set_hdr_mode: Option<extern "C" fn(bool)>,
    rumble_triggers: Option<extern "C" fn(u16, u16, u16)>,
    set_motion_event_state: Option<extern "C" fn(u16, u8, u16)>,
    set_controller_led: Option<extern "C" fn(u16, u8, u8, u8)>,
    set_adaptive_triggers: Option<extern "C" fn(u16, u8, u8, u8, *mut u8, *mut u8)>,
}

type StartConnection = unsafe extern "C" fn(
    *const ServerInformation,
    *const StreamConfiguration,
    *mut ConnectionCallbacks,
    *mut VideoCallbacks,
    *mut AudioCallbacks,
    *mut c_void,
    c_int,
    *mut c_void,
    c_int,
) -> c_int;
type GetText = unsafe extern "C" fn() -> *const c_char;
type GetStageName = unsafe extern "C" fn(c_int) -> *const c_char;
type SendControllerArrival = unsafe extern "C" fn(u8, u16, u8, u32, u16) -> c_int;
type SendController = unsafe extern "C" fn(
    u8,
    u16,
    c_int,
    c_uchar,
    c_uchar,
    c_short,
    c_short,
    c_short,
    c_short,
) -> c_int;

pub(super) struct Streaming {
    launch_query: GetText,
    stage_name: GetStageName,
    start: StartConnection,
    stop: unsafe extern "C" fn(),
    send_controller_arrival: SendControllerArrival,
    send_controller: SendController,
}

impl Streaming {
    /// # Safety
    /// `library` is `moonlight-common-c`, and the functions are called only while it is loaded.
    pub(super) unsafe fn load(library: &libloading::Library) -> Result<Self> {
        // SAFETY: each function has the type that its header declares.
        unsafe {
            Ok(Self {
                launch_query: *library.get(b"LiGetLaunchUrlQueryParameters\0")?,
                stage_name: *library.get(b"LiGetStageName\0")?,
                start: *library.get(b"LiStartConnection\0")?,
                stop: *library.get(b"LiStopConnection\0")?,
                send_controller_arrival: *library.get(b"LiSendControllerArrivalEvent\0")?,
                send_controller: *library.get(b"LiSendMultiControllerEvent\0")?,
            })
        }
    }
}

/// Who the callbacks are for. That of an end comes from a thread that the library does not
/// wait for: one that came later than the start of the next stream would end that one.
static CURRENT: RwLock<Option<Arc<dyn Receiver>>> = RwLock::new(None);
/// The stage that failed, with its code, while a stream starts.
static FAILED: Mutex<Option<(c_int, c_int)>> = Mutex::new(None);
/// Held for as long as a stream lasts.
static ONLY_ONE: Mutex<()> = Mutex::new(());

/// What the computer gave for a stream, and what it was asked for.
pub(crate) struct Connection<'a> {
    pub address: IpAddr,
    pub version: &'a str,
    pub geforce_version: &'a str,
    pub session: &'a str,
    pub codecs: i32,
    pub settings: &'a Settings,
    pub key: [u8; 16],
    pub key_id: u32,
}

/// The stream that the library has open, which it ends when this is dropped.
pub(crate) struct OpenStream {
    library: Arc<Library>,
    _only_one: MutexGuard<'static, ()>,
}

impl Library {
    /// What the library adds to the request for a stream.
    pub(crate) fn launch_query(&self) -> Result<String> {
        // SAFETY: the function gives a constant text.
        unsafe { super::text((self.streaming.launch_query)()) }
    }

    /// Opens a stream, whose picture and sound go to `receiver`.
    pub(crate) fn stream(
        self: Arc<Self>,
        connection: &Connection<'_>,
        receiver: Arc<dyn Receiver>,
    ) -> Result<OpenStream> {
        let only_one = match ONLY_ONE.try_lock() {
            Ok(only_one) => only_one,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => {
                return Err(Error::Stream {
                    stage: "another stream".to_owned(),
                    code: 0,
                });
            }
        };
        let configuration = configuration(connection)?;
        let address = c_string(&connection.address.to_string())?;
        let version = c_string(connection.version)?;
        let geforce_version = c_string(connection.geforce_version)?;
        let session = c_string(connection.session)?;
        let server = ServerInformation {
            address: address.as_ptr(),
            app_version: version.as_ptr(),
            gfe_version: geforce_version.as_ptr(),
            rtsp_session_url: session.as_ptr(),
            codec_mode_support: connection.codecs,
        };
        let mut connection_callbacks = CONNECTION_CALLBACKS;
        let mut video_callbacks = VideoCallbacks {
            capabilities: c_int::from(connection.settings.slices) << SLICES_PER_PICTURE,
            ..VIDEO_CALLBACKS
        };
        let mut audio_callbacks = AUDIO_CALLBACKS;
        *lock(&FAILED) = None;
        set_current(Some(receiver));
        // SAFETY: the texts are C strings, and the library copies all that it is given before
        // it returns. The callbacks have the types that the header declares, and find their
        // receiver in `CURRENT`. No other stream is open, as `only_one` shows.
        let status = unsafe {
            (self.streaming.start)(
                &raw const server,
                &raw const configuration,
                &raw mut connection_callbacks,
                &raw mut video_callbacks,
                &raw mut audio_callbacks,
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                0,
            )
        };
        if status != 0 {
            set_current(None);
            let stage = match *lock(&FAILED) {
                // SAFETY: the library gave the stage, and its name is a constant text.
                Some((stage, _)) => unsafe { super::text((self.streaming.stage_name)(stage))? },
                None => "what was asked".to_owned(),
            };
            return Err(Error::Stream {
                stage,
                code: status,
            });
        }
        Ok(OpenStream {
            library: self,
            _only_one: only_one,
        })
    }
}

impl OpenStream {
    /// Announces the controller `number`, one of those of `connected`, a bit for each.
    pub(crate) fn announce(&self, number: u8, connected: u16, controller: Controller) {
        // SAFETY: a stream is open. The library only queues the event.
        let status = unsafe {
            (self.library.streaming.send_controller_arrival)(
                number,
                connected,
                controller.family as u8,
                controller.buttons,
                controller.abilities,
            )
        };
        report(status);
    }

    /// Tells the state of the controller `number`. One that is not in `connected` leaves.
    pub(crate) fn send(&self, number: u8, connected: u16, state: ControllerState) {
        // SAFETY: a stream is open. The library only queues the event.
        let status = unsafe {
            (self.library.streaming.send_controller)(
                number,
                connected,
                state.buttons.cast_signed(),
                state.left_trigger,
                state.right_trigger,
                state.left_stick.0,
                state.left_stick.1,
                state.right_stick.0,
                state.right_stick.1,
            )
        };
        report(status);
    }
}

/// An event is lost only when the stream is ending, which the receiver learns by itself.
fn report(status: c_int) {
    if status != 0 {
        eprintln!("an event of a controller was not sent: {status}");
    }
}

impl Drop for OpenStream {
    fn drop(&mut self) {
        // SAFETY: a stream is open, and only this ends it. The callbacks have all returned
        // when the function does, but for that of the end, which holds its receiver.
        unsafe { (self.library.streaming.stop)() };
        set_current(None);
    }
}

fn configuration(connection: &Connection<'_>) -> Result<StreamConfiguration> {
    let settings = connection.settings;
    let mut iv = [0; 16];
    iv[..4].copy_from_slice(&connection.key_id.to_be_bytes());
    let bit_rate = settings.bit_rate.try_into();
    Ok(StreamConfiguration {
        width: settings.width.into(),
        height: settings.height.into(),
        fps: settings.rate.into(),
        bitrate: bit_rate.map_err(|_| Error::Invalid("the bit rate".to_owned()))?,
        packet_size: PACKET_SIZE,
        streaming_remotely: STREAM_CFG_AUTO,
        audio_configuration: STEREO,
        supported_video_formats: settings
            .codecs
            .iter()
            .fold(0, |formats, &codec| formats | format(codec)),
        client_refresh_rate_x100: c_int::from(settings.rate) * 100,
        color_space: COLORSPACE_REC_709,
        color_range: COLOR_RANGE_LIMITED,
        encryption_flags: ENCFLG_ALL,
        remote_input_aes_key: connection.key,
        remote_input_aes_iv: iv,
    })
}

fn format(codec: Codec) -> c_int {
    match codec {
        Codec::H264 => VIDEO_FORMAT_H264,
        Codec::Hevc => VIDEO_FORMAT_H265,
        Codec::Av1 => VIDEO_FORMAT_AV1_MAIN8,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn set_current(receiver: Option<Arc<dyn Receiver>>) {
    let mut current = CURRENT.write().unwrap_or_else(PoisonError::into_inner);
    let before = mem::replace(&mut *current, receiver);
    // Dropping a receiver may wait for a thread of its own, which may be in a callback.
    drop(current);
    drop(before);
}

fn current() -> Option<Arc<dyn Receiver>> {
    CURRENT
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

const VIDEO_CALLBACKS: VideoCallbacks = VideoCallbacks {
    setup: set_up_video,
    start: nothing,
    stop: nothing,
    cleanup: nothing,
    submit_decode_unit: take_picture,
    capabilities: 0,
};

const AUDIO_CALLBACKS: AudioCallbacks = AudioCallbacks {
    init: set_up_audio,
    start: nothing,
    stop: nothing,
    cleanup: nothing,
    decode_and_play_sample: take_sound,
    capabilities: 0,
};

const CONNECTION_CALLBACKS: ConnectionCallbacks = ConnectionCallbacks {
    stage_starting: None,
    stage_complete: None,
    stage_failed: Some(fail),
    connection_started: None,
    connection_terminated: Some(end),
    rumble: Some(vibrate),
    connection_status_update: Some(tell_quality),
    set_hdr_mode: None,
    rumble_triggers: None,
    set_motion_event_state: None,
    set_controller_led: None,
    set_adaptive_triggers: None,
};

extern "C" fn nothing() {}

extern "C" fn set_up_video(
    video_format: c_int,
    width: c_int,
    height: c_int,
    _rate: c_int,
    _context: *mut c_void,
    _flags: c_int,
) -> c_int {
    let codec = [Codec::H264, Codec::Hevc, Codec::Av1]
        .into_iter()
        .find(|&codec| format(codec) == video_format);
    match (
        codec,
        u16::try_from(width),
        u16::try_from(height),
        current(),
    ) {
        (Some(codec), Ok(width), Ok(height), Some(receiver)) => {
            receiver.start(codec, width, height);
            0
        }
        _ => -1,
    }
}

/// # Safety
/// The library gives a picture that is whole, and valid until this returns.
unsafe extern "C" fn take_picture(unit: *const DecodeUnit) -> c_int {
    let Some(receiver) = current() else {
        return DR_OK;
    };
    // SAFETY: the caller vouches for the picture, and each buffer is as long as it says.
    let (data, whole) = unsafe {
        let unit = &*unit;
        let mut data = Vec::with_capacity(unit.full_length.try_into().unwrap_or(0));
        let mut buffer = unit.buffers;
        while let Some(part) = buffer.as_ref() {
            data.extend_from_slice(bytes(part.data, part.length));
            buffer = part.next;
        }
        (data, unit.frame_type == FRAME_TYPE_IDR)
    };
    if receiver.picture(data, whole) {
        DR_OK
    } else {
        DR_NEED_IDR
    }
}

extern "C" fn set_up_audio(
    _configuration: c_int,
    _opus: *const c_void,
    _context: *mut c_void,
    _flags: c_int,
) -> c_int {
    0
}

/// # Safety
/// The library gives a packet as long as it says, valid until this returns, or a null one of
/// no length in place of one that was lost.
unsafe extern "C" fn take_sound(data: *const u8, length: c_int) {
    if let Some(receiver) = current() {
        // SAFETY: the caller vouches for the packet.
        let packet = (!data.is_null()).then(|| unsafe { bytes(data, length) });
        receiver.sound(packet);
    }
}

/// # Safety
/// `data` is valid for `length` bytes.
unsafe fn bytes<'a>(data: *const u8, length: c_int) -> &'a [u8] {
    match usize::try_from(length) {
        // SAFETY: the caller vouches for it.
        Ok(length) if length > 0 => unsafe { std::slice::from_raw_parts(data, length) },
        _ => &[],
    }
}

extern "C" fn fail(stage: c_int, code: c_int) {
    *lock(&FAILED) = Some((stage, code));
}

extern "C" fn end(code: c_int) {
    if let Some(receiver) = current() {
        receiver.end(match code {
            GRACEFUL_TERMINATION => End::Closed,
            UNEXPECTED_EARLY_TERMINATION => End::NoPicture,
            code => End::Broken(code),
        });
    }
}

extern "C" fn vibrate(controller: c_ushort, low: c_ushort, high: c_ushort) {
    if let (Some(receiver), Ok(controller)) = (current(), controller.try_into()) {
        receiver.vibrate(controller, low, high);
    }
}

extern "C" fn tell_quality(status: c_int) {
    if let Some(receiver) = current() {
        receiver.quality(status == CONN_STATUS_OKAY);
    }
}
