//! The evaluation of the achievements of a game, after each of its frames.

#![allow(unsafe_code)]

use std::alloc::{Layout, handle_alloc_error};
use std::cell::RefCell;
use std::ffi::{CString, c_char, c_int, c_uint, c_void};
use std::marker::PhantomData;
use std::ptr::{self, NonNull};

/// `RC_RUNTIME_EVENT_ACHIEVEMENT_TRIGGERED`
const TRIGGERED: u8 = 3;

#[repr(C)]
struct RawRuntime {
    _opaque: [u8; 0],
    _not_send: PhantomData<*mut u8>,
}

#[repr(C)]
struct Event {
    id: u32,
    value: i32,
    kind: u8,
}

type OnEvent = extern "C" fn(*const Event);
type Peek = extern "C" fn(address: u32, bytes: u32, reader: *mut c_void) -> u32;

unsafe extern "C" {
    fn rc_runtime_alloc() -> *mut RawRuntime;
    fn rc_runtime_destroy(runtime: *mut RawRuntime);
    fn rc_runtime_activate_achievement(
        runtime: *mut RawRuntime,
        id: u32,
        condition: *const c_char,
        lua: *mut c_void,
        lua_functions: c_int,
    ) -> c_int;
    fn rc_runtime_deactivate_achievement(runtime: *mut RawRuntime, id: u32);
    fn rc_runtime_get_achievement_measured(
        runtime: *const RawRuntime,
        id: u32,
        value: *mut c_uint,
        target: *mut c_uint,
    ) -> c_int;
    fn rc_runtime_do_frame(
        runtime: *mut RawRuntime,
        on_event: OnEvent,
        peek: Peek,
        reader: *mut c_void,
        lua: *mut c_void,
    );
}

thread_local! {
    /// The achievements unlocked by the frame under evaluation: `rcheevos` gives its
    /// handler of events nothing that tells one runtime from another.
    static UNLOCKED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// A condition that this version of `rcheevos` does not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotUnderstood;

/// How far a player is from an achievement that counts something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Measured {
    pub value: u32,
    pub target: u32,
}

/// The achievements that are watched in a game.
pub struct Runtime(NonNull<RawRuntime>);

impl Runtime {
    #[expect(clippy::new_without_default, reason = "it allocates")]
    pub fn new() -> Self {
        // SAFETY: the call has no precondition.
        match NonNull::new(unsafe { rc_runtime_alloc() }) {
            Some(runtime) => Self(runtime),
            None => handle_alloc_error(Layout::new::<RawRuntime>()),
        }
    }

    pub fn watch(&mut self, id: u32, condition: &str) -> Result<(), NotUnderstood> {
        let condition = CString::new(condition).map_err(|_| NotUnderstood)?;
        // SAFETY: the runtime is alive, and the condition, which ends with a zero, is read
        // during the call only.
        let result = unsafe {
            rc_runtime_activate_achievement(
                self.0.as_ptr(),
                id,
                condition.as_ptr(),
                ptr::null_mut(),
                0,
            )
        };
        if result == 0 {
            Ok(())
        } else {
            Err(NotUnderstood)
        }
    }

    /// Evaluates a frame and returns what it unlocked, which is then no longer watched.
    ///
    /// `read` gives a byte of the console's memory, 0 where there is none.
    pub fn frame<R: Fn(u32) -> u8>(&mut self, read: &R) -> Vec<u32> {
        // SAFETY: the runtime is alive, `peek::<R>` is given the reader it expects, alive
        // during the call, and neither of the two functions comes back into the runtime.
        unsafe {
            rc_runtime_do_frame(
                self.0.as_ptr(),
                on_event,
                peek::<R>,
                ptr::from_ref(read).cast_mut().cast(),
                ptr::null_mut(),
            );
        }
        let unlocked = UNLOCKED.take();
        for id in &unlocked {
            // SAFETY: the runtime is alive.
            unsafe { rc_runtime_deactivate_achievement(self.0.as_ptr(), *id) };
        }
        unlocked
    }

    /// `None` for an achievement that counts nothing, or is not watched.
    pub fn measured(&self, id: u32) -> Option<Measured> {
        let (mut value, mut target) = (0, 0);
        // SAFETY: the runtime is alive, and both results are written during the call only.
        unsafe {
            rc_runtime_get_achievement_measured(self.0.as_ptr(), id, &mut value, &mut target);
        }
        (target != 0).then_some(Measured { value, target })
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: the runtime is alive and nothing uses it after this.
        unsafe { rc_runtime_destroy(self.0.as_ptr()) }
    }
}

extern "C" fn on_event(event: *const Event) {
    // SAFETY: `rcheevos` passes an event that lives during the call.
    let event = unsafe { &*event };
    if event.kind == TRIGGERED {
        UNLOCKED.with_borrow_mut(|unlocked| unlocked.push(event.id));
    }
}

extern "C" fn peek<R: Fn(u32) -> u8>(address: u32, bytes: u32, reader: *mut c_void) -> u32 {
    // SAFETY: `Runtime::frame` passes a reader of this type, which it borrows meanwhile.
    let read = unsafe { &*reader.cast::<R>() };
    (0..bytes.min(4)).fold(0, |value, index| {
        value | u32::from(read(address.wrapping_add(index))) << (8 * index)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_achievement_is_unlocked_once_when_its_condition_becomes_true() {
        let mut runtime = Runtime::new();
        assert_eq!(runtime.watch(u32::MAX, "0xH0002=5"), Ok(()));
        assert!(runtime.frame(&|_| 0).is_empty());
        let reached = |address| if address == 2 { 5 } else { 0 };
        assert_eq!(runtime.frame(&reached), [u32::MAX]);
        assert!(runtime.frame(&|_| 0).is_empty());
        assert!(runtime.frame(&reached).is_empty());
    }

    #[test]
    fn a_condition_true_from_the_start_waits_to_be_false() {
        let mut runtime = Runtime::new();
        assert_eq!(runtime.watch(1, "0xH0002=5"), Ok(()));
        assert!(runtime.frame(&|_| 5).is_empty());
        assert!(runtime.frame(&|_| 0).is_empty());
        assert_eq!(runtime.frame(&|_| 5), [1]);
    }

    #[test]
    fn several_bytes_are_read_with_the_lowest_first() {
        let mut runtime = Runtime::new();
        assert_eq!(runtime.watch(1, "0xX0004=67305985"), Ok(()));
        runtime.frame(&|_| 0);
        let bytes = |address: u32| match address {
            4..=7 => (address - 3) as u8,
            _ => 0,
        };
        assert_eq!(runtime.frame(&bytes), [1]);
    }

    #[test]
    fn what_an_achievement_counts_is_told() {
        let mut runtime = Runtime::new();
        assert_eq!(runtime.watch(1, "M:0xH0001>=100"), Ok(()));
        assert_eq!(runtime.watch(2, "0xH0001=99"), Ok(()));
        runtime.frame(&|_| 0);
        runtime.frame(&|_| 37);
        let expected = Measured {
            value: 37,
            target: 100,
        };
        assert_eq!(runtime.measured(1), Some(expected));
        assert_eq!(runtime.measured(2), None);
        assert_eq!(runtime.measured(3), None);
    }

    #[test]
    fn a_condition_that_makes_no_sense_is_refused_and_the_others_stay() {
        let mut runtime = Runtime::new();
        assert_eq!(runtime.watch(1, "0xH0001=1"), Ok(()));
        assert_eq!(runtime.watch(2, "what is this"), Err(NotUnderstood));
        assert_eq!(runtime.watch(3, "0xH0001=1\0"), Err(NotUnderstood));
        runtime.frame(&|_| 0);
        assert_eq!(runtime.frame(&|_| 1), [1]);
    }
}
