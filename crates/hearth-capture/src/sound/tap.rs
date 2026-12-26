//! The node that takes the sound in: a filter with inputs only, which PipeWire calls once in
//! each cycle, right after the nodes it is linked to.
//!
//! PipeWire adds up what is linked to one input, so all the nodes of the game are mixed there,
//! in step. The node has no media class, by which the session manager would link it to a
//! microphone or offer it as an output.
#![allow(unsafe_code)]

use std::f32::consts::FRAC_1_SQRT_2;
use std::ffi::{CStr, c_char, c_void};
use std::ptr::{self, NonNull};
use std::slice;
use std::time::Duration;

use pipewire as pw;
use pw::core::CoreRc;
use pw::properties::properties;
use pw::spa::sys::{SPA_DIRECTION_INPUT, spa_hook, spa_io_position};
use pw::sys;

use super::queue::Writer;
use super::{CHANNELS, Error, RATE};

/// An input, for the channels that have the same part in stereo.
pub(super) struct Input {
    pub(super) name: &'static str,
    left: f32,
    right: f32,
}

const fn input(name: &'static str, left: f32, right: f32) -> Input {
    Input { name, left, right }
}

pub(super) const LEFT: usize = 0;
pub(super) const RIGHT: usize = 1;
pub(super) const CENTER: usize = 2;
pub(super) const SURROUND_LEFT: usize = 3;
pub(super) const SURROUND_RIGHT: usize = 4;
pub(super) const REAR: usize = 5;
pub(super) const LOW: usize = 6;
/// With the weights that PipeWire gives them when the console itself plays in stereo.
pub(super) const INPUTS: [Input; 7] = [
    input("left", 1.0, 0.0),
    input("right", 0.0, 1.0),
    input("center", FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    input("surround-left", FRAC_1_SQRT_2, 0.0),
    input("surround-right", 0.0, FRAC_1_SQRT_2),
    input("rear", 0.5, 0.5),
    input("low", 0.5 * FRAC_1_SQRT_2, 0.5 * FRAC_1_SQRT_2),
];

/// The cycle asked of the graph, 5.3 ms. The graph takes the shortest that one of its nodes
/// asks for.
const LATENCY: &str = "256/48000";

/// What the thread of the sound works with.
struct Process {
    ports: [NonNull<c_void>; INPUTS.len()],
    writer: Writer,
    next: Option<Next>,
}

/// Where a block follows the last one.
struct Next {
    clock: u32,
    position: u64,
    /// Later than the clock can be late, in nanoseconds: it stands still while nothing plays,
    /// and goes on from the same position.
    before: u64,
}

/// The filter, connected.
pub(super) struct Tap {
    filter: NonNull<sys::pw_filter>,
    /// PipeWire keeps the address of both until the filter is destroyed.
    process: NonNull<Process>,
    listener: NonNull<spa_hook>,
    /// The filter belongs to the connection.
    _core: CoreRc,
}

static EVENTS: sys::pw_filter_events = sys::pw_filter_events {
    version: sys::PW_VERSION_FILTER_EVENTS,
    destroy: None,
    state_changed: Some(state_changed),
    io_changed: None,
    param_changed: None,
    add_buffer: None,
    remove_buffer: None,
    process: Some(process),
    drained: None,
    command: None,
};

impl Tap {
    pub(super) fn new(core: CoreRc, writer: Writer) -> Result<Tap, Error> {
        let properties = properties! {
            *pw::keys::NODE_NAME => "hearth-capture",
            *pw::keys::NODE_LATENCY => LATENCY,
            // Without a game to listen to, there is nothing to run for.
            "node.want-driver" => "false",
        };
        // SAFETY: the core is connected, and the filter takes the properties over.
        let filter = unsafe {
            sys::pw_filter_new(
                core.as_raw_ptr(),
                c"hearth-capture".as_ptr(),
                properties.into_raw(),
            )
        };
        let filter = NonNull::new(filter).ok_or(Error::Tap)?;
        let ports = match add_inputs(filter) {
            Ok(ports) => ports,
            Err(error) => {
                // SAFETY: the filter was made above and nothing else has it.
                unsafe { sys::pw_filter_destroy(filter.as_ptr()) };
                return Err(error);
            }
        };
        let process = Box::new(Process {
            ports,
            writer,
            next: None,
        });
        // SAFETY: a hook is a list and pointers, for which zeros mean none.
        let listener: Box<spa_hook> = Box::new(unsafe { std::mem::zeroed() });
        // From here on, dropping it destroys the filter.
        let tap = Tap {
            filter,
            process: NonNull::from(Box::leak(process)),
            listener: NonNull::from(Box::leak(listener)),
            _core: core,
        };
        // SAFETY: the hook and the data stay where they are until the filter is destroyed, and
        // the events are for these versions of them.
        let connected = unsafe {
            sys::pw_filter_add_listener(
                filter.as_ptr(),
                tap.listener.as_ptr(),
                &raw const EVENTS,
                tap.process.as_ptr().cast(),
            );
            sys::pw_filter_connect(
                filter.as_ptr(),
                sys::pw_filter_flags_PW_FILTER_FLAG_RT_PROCESS,
                ptr::null_mut(),
                0,
            )
        };
        if connected < 0 {
            return Err(Error::Tap);
        }
        Ok(tap)
    }

    /// The node's id, once the server has given it one.
    pub(super) fn node(&self) -> Option<u32> {
        // SAFETY: the filter is alive as long as this value.
        let id = unsafe { sys::pw_filter_get_node_id(self.filter.as_ptr()) };
        (id != sys::PW_ID_ANY).then_some(id)
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        // SAFETY: the filter is this value's and is destroyed once, which waits for a call to
        // `process` to end and unhooks the listener. Nothing else has the two boxes then.
        unsafe {
            sys::pw_filter_destroy(self.filter.as_ptr());
            drop(Box::from_raw(self.process.as_ptr()));
            drop(Box::from_raw(self.listener.as_ptr()));
        }
    }
}

fn add_inputs(filter: NonNull<sys::pw_filter>) -> Result<[NonNull<c_void>; INPUTS.len()], Error> {
    let mut ports = [NonNull::dangling(); INPUTS.len()];
    for (port, input) in ports.iter_mut().zip(INPUTS) {
        let properties = properties! {
            *pw::keys::FORMAT_DSP => "32 bit float mono audio",
            *pw::keys::PORT_NAME => input.name,
        };
        // SAFETY: the filter is alive and not connected yet, and takes the properties over. The
        // port needs no data of its own: what is returned only names it.
        let added = unsafe {
            sys::pw_filter_add_port(
                filter.as_ptr(),
                SPA_DIRECTION_INPUT,
                sys::pw_filter_port_flags_PW_FILTER_PORT_FLAG_MAP_BUFFERS,
                0,
                properties.into_raw(),
                ptr::null_mut(),
                0,
            )
        };
        *port = NonNull::new(added).ok_or(Error::Tap)?;
    }
    Ok(ports)
}

/// Mixes down what one cycle brought and hands it over.
unsafe extern "C" fn process(data: *mut c_void, position: *mut spa_io_position) {
    // SAFETY: PipeWire gives back the `Process` of the listener, which only this thread uses
    // while the filter is connected.
    let process = unsafe { &mut *data.cast::<Process>() };
    // SAFETY: the position is null or that of the cycle, which nothing changes during it.
    let Some(clock) = (unsafe { position.as_ref() }).map(|position| &position.clock) else {
        return;
    };
    if clock.rate.denom != RATE {
        return;
    }
    let Ok(frames) = u32::try_from(clock.duration) else {
        return;
    };
    let inputs = process.ports.map(|port| {
        // SAFETY: the port is one of the filter's. A buffer holds a whole cycle, and stays as it
        // is until the end of it.
        unsafe {
            let samples = sys::pw_filter_get_dsp_buffer(port.as_ptr(), frames).cast::<f32>();
            (!samples.is_null()).then(|| slice::from_raw_parts(samples, frames as usize))
        }
    });
    if inputs.iter().all(Option::is_none) {
        return;
    }
    // The position counts the cycles that this node missed too.
    let follows = process.next.as_ref().is_some_and(|next| {
        (next.clock, next.position) == (clock.id, clock.position) && clock.nsec < next.before
    });
    process.next = Some(Next {
        clock: clock.id,
        position: clock.position + clock.duration,
        before: clock.nsec + 2 * clock.duration * 1_000_000_000 / u64::from(RATE),
    });
    process.writer.write(
        Duration::from_nanos(clock.nsec),
        follows,
        (0..frames as usize).map(|frame| {
            let mut mixed = [0.0; CHANNELS];
            for (samples, input) in inputs.iter().zip(&INPUTS) {
                if let Some(samples) = samples {
                    mixed[0] += input.left * samples[frame];
                    mixed[1] += input.right * samples[frame];
                }
            }
            mixed
        }),
    );
}

unsafe extern "C" fn state_changed(
    _: *mut c_void,
    _: sys::pw_filter_state,
    state: sys::pw_filter_state,
    error: *const c_char,
) {
    if state == sys::pw_filter_state_PW_FILTER_STATE_ERROR && !error.is_null() {
        // SAFETY: PipeWire gives a C string that lives through the call.
        let error = unsafe { CStr::from_ptr(error) }.to_string_lossy();
        tracing::error!(%error, "the capture of the game's sound failed");
    }
}
