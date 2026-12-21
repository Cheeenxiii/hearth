//! GPU timer queries, which the game host uses once to find out how much
//! of the television the GPU can draw (ADR 0024).
#![allow(unsafe_code)]

use std::time::{Duration, Instant};

use glow::HasContext as _;

/// `GPU_DISJOINT_EXT`, which `glow` does not name.
const GPU_DISJOINT: u32 = 0x8FBB;
/// How long a query may take to answer: the GPU has finished the frames it
/// was given well before.
const ANSWER_DEADLINE: Duration = Duration::from_millis(500);

/// What the GPU offers the original screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    /// Targets of 16 bit floats, which the composite signal needs.
    pub float_targets: bool,
    /// `EXT_disjoint_timer_query`.
    pub timer_queries: bool,
}

impl Capabilities {
    pub fn of(gl: &glow::Context) -> Capabilities {
        let extensions = gl.supported_extensions();
        let has = |name: &str| extensions.contains(name);
        Capabilities {
            float_targets: has("GL_EXT_color_buffer_float")
                || has("GL_EXT_color_buffer_half_float"),
            timer_queries: has("GL_EXT_disjoint_timer_query"),
        }
    }
}

/// Measures what the GPU takes to run some drawing.
///
/// # Safety
/// The context is current, supports timer queries and has no query of
/// `TIME_ELAPSED` active.
pub unsafe fn time(gl: &glow::Context, drawing: impl FnOnce()) -> Option<Duration> {
    // SAFETY: guaranteed by the caller.
    unsafe {
        let query = gl.create_query().ok()?;
        // A disjoint event, such as a GPU reset, invalidates the timings of
        // the queries made before it: read the flag to clear it.
        let _ = gl.get_parameter_i32(GPU_DISJOINT);
        gl.begin_query(glow::TIME_ELAPSED, query);
        drawing();
        gl.end_query(glow::TIME_ELAPSED);
        let started = Instant::now();
        let elapsed = loop {
            if gl.get_query_parameter_u32(query, glow::QUERY_RESULT_AVAILABLE) != 0 {
                break Some(gl.get_query_parameter_u64(query, glow::QUERY_RESULT));
            }
            if started.elapsed() > ANSWER_DEADLINE {
                break None;
            }
            std::thread::yield_now();
        };
        let disjoint = gl.get_parameter_i32(GPU_DISJOINT) != 0;
        gl.delete_query(query);
        elapsed.filter(|_| !disjoint).map(Duration::from_nanos)
    }
}
