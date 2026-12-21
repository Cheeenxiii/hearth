//! GPU timer queries, which the game host uses once to find out how much
//! of the television the GPU can draw (ADR 0024).
#![allow(unsafe_code)]

use std::time::Duration;

use glow::HasContext as _;

/// `GPU_DISJOINT_EXT`, which `glow` does not name.
const GPU_DISJOINT: u32 = 0x8FBB;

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

/// What a timer query gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timing {
    Measured(Duration),
    /// The GPU cannot tell, for this reason.
    Unusable(&'static str),
}

/// Measures what the GPU takes to run some drawing.
///
/// # Safety
/// The context is current, supports timer queries and has no query of
/// `TIME_ELAPSED` active.
pub unsafe fn time(gl: &glow::Context, drawing: impl FnOnce()) -> Timing {
    // SAFETY: guaranteed by the caller.
    unsafe {
        let Ok(query) = gl.create_query() else {
            return Timing::Unusable("no query object");
        };
        // A disjoint event, such as a GPU reset, invalidates the timings of
        // the queries made before it: read the flag to clear it.
        let _ = gl.get_parameter_i32(GPU_DISJOINT);
        gl.begin_query(glow::TIME_ELAPSED, query);
        drawing();
        gl.end_query(glow::TIME_ELAPSED);
        // Once the GPU has finished, the result is there to read.
        gl.finish();
        let available = gl.get_query_parameter_u32(query, glow::QUERY_RESULT_AVAILABLE) != 0;
        let disjoint = gl.get_parameter_i32(GPU_DISJOINT) != 0;
        let elapsed = available.then(|| gl.get_query_parameter_u64(query, glow::QUERY_RESULT));
        gl.delete_query(query);
        match elapsed {
            _ if disjoint => Timing::Unusable("the GPU reported a disjoint event"),
            None => Timing::Unusable("the query had no result once the GPU had finished"),
            Some(nanoseconds) => Timing::Measured(Duration::from_nanos(nanoseconds)),
        }
    }
}
