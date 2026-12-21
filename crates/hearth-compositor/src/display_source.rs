//! Dispatches Wayland client requests from the event loop.
//!
//! Smithay hands out the display behind a `NoIoDrop` wrapper whose mutable
//! access is `unsafe`; this module is the only place that takes it.
#![allow(unsafe_code)]

use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction};
use smithay::reexports::wayland_server::Display;

use crate::state::State;

/// Registers `display` so that client requests are dispatched whenever its
/// file descriptor is readable.
pub fn insert(
    loop_handle: &LoopHandle<'static, State>,
    display: Display<State>,
) -> anyhow::Result<()> {
    loop_handle
        .insert_source(
            Generic::new(display, Interest::READ, Mode::Level),
            |_, display, state| {
                // SAFETY: the display is only dropped with its event source;
                // dispatching does not close or replace its file descriptor.
                let display = unsafe { display.get_mut() };
                display.dispatch_clients(state)?;
                Ok(PostAction::Continue)
            },
        )
        .map_err(|e| e.error)?;
    Ok(())
}
