//! How long the GPU takes to draw each frame of a core, without waiting for it (ADR 0048).
#![allow(unsafe_code)]

use std::collections::VecDeque;
use std::time::Duration;

use glow::HasContext as _;

/// `GPU_DISJOINT_EXT`, which `glow` does not name.
pub const GPU_DISJOINT: u32 = 0x8FBB;

/// The frames whose time may be awaited. The GPU is never this far behind the game: one that
/// answers later is not timed for a while.
const AWAITED: usize = 8;

/// Whether the current context has the timer queries of `EXT_disjoint_timer_query`.
pub fn is_supported(gl: &glow::Context) -> bool {
    gl.supported_extensions()
        .contains("GL_EXT_disjoint_timer_query")
}

/// Times the frames drawn in one context. Its query objects go with that context.
#[derive(Default)]
pub struct Timer {
    /// The query of the frame being drawn.
    running: Option<glow::Query>,
    /// Those of the frames drawn since, oldest first, and whether their times are good.
    awaited: VecDeque<(glow::Query, bool)>,
    free: Vec<glow::Query>,
    times: VecDeque<Duration>,
}

impl Timer {
    /// Starts to time a frame, and takes the times that the GPU has finished.
    ///
    /// # Safety
    /// The timer's context is current and supports timer queries.
    pub unsafe fn begin(&mut self, gl: &glow::Context) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            self.collect(gl);
            if self.awaited.len() < AWAITED {
                self.running = self.free.pop().or_else(|| gl.create_query().ok());
            }
            if let Some(query) = self.running {
                gl.begin_query(glow::TIME_ELAPSED, query);
            }
        }
    }

    /// The frame is drawn.
    ///
    /// # Safety
    /// As for [`Timer::begin`].
    pub unsafe fn end(&mut self, gl: &glow::Context) {
        if let Some(query) = self.running.take() {
            // SAFETY: guaranteed by the caller.
            unsafe { gl.end_query(glow::TIME_ELAPSED) };
            self.awaited.push_back((query, true));
        }
    }

    /// The time of the oldest frame not taken yet.
    pub fn take(&mut self) -> Option<Duration> {
        self.times.pop_front()
    }

    /// # Safety
    /// As for [`Timer::begin`].
    unsafe fn collect(&mut self, gl: &glow::Context) {
        if self.awaited.is_empty() {
            return;
        }
        // SAFETY: guaranteed by the caller; a result is read only once it is available.
        unsafe {
            let mut read = Vec::new();
            while let Some(&(query, good)) = self.awaited.front()
                && gl.get_query_parameter_u32(query, glow::QUERY_RESULT_AVAILABLE) != 0
            {
                if good {
                    let nanoseconds = gl.get_query_parameter_u64(query, glow::QUERY_RESULT);
                    read.push(Duration::from_nanos(nanoseconds));
                }
                self.awaited.pop_front();
                self.free.push(query);
            }
            // An event such as a reset or a change of clock makes the times taken across it
            // wrong, whenever the GPU finishes them. Reading the flag clears it, so it comes
            // after the results that it tells of.
            let disjoint = gl.get_parameter_i32(GPU_DISJOINT) != 0;
            let pending = self.awaited.iter_mut().map(|(_, good)| good);
            self.times.extend(trusted(read, pending, disjoint));
        }
    }
}

/// Those of the times `read` that can be trusted. After a `disjoint` event none can, nor the
/// `pending` ones.
fn trusted<'a>(
    read: Vec<Duration>,
    pending: impl Iterator<Item = &'a mut bool>,
    disjoint: bool,
) -> Vec<Duration> {
    if disjoint {
        pending.for_each(|good| *good = false);
        return Vec::new();
    }
    read
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disjoint_event_spoils_the_times_read_and_those_to_come() {
        let read = vec![Duration::from_millis(5)];
        let mut pending = [true, true];
        assert_eq!(trusted(read.clone(), pending.iter_mut(), false), read);
        assert_eq!(pending, [true, true]);
        assert_eq!(trusted(read, pending.iter_mut(), true), []);
        assert_eq!(pending, [false, false]);
    }
}
