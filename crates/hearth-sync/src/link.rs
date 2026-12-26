//! What both ends need: a thread that writes, the questions that wait for an answer, and the
//! bounds of what may be asked at once.

use std::collections::HashMap;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;
use std::{io, thread};

use crate::frame::{End, Frame, FrameError, Kind};

/// How long an end may leave what it is told unread. It does nothing else than read.
const UNREAD: Duration = Duration::from_secs(30);

/// Calls of the store that may be under way at once.
pub(crate) const CALLS_AT_ONCE: usize = 16;

/// Asks that may be under way at once. They are apart, since another device decides how many
/// there are, and they would hold up the saves.
pub(crate) const ASKS_AT_ONCE: usize = 4;

/// Bytes of the calls and the asks under way, at most: one of the largest always fits.
const BYTES_AT_ONCE: usize = 64 << 20;

/// Every state behind these locks is whole between two statements.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Frames to write, in their order. Nobody waits for the other end to read them.
#[derive(Clone)]
pub(crate) struct Outbox(mpsc::Sender<(Frame, Option<Held>)>);

impl Outbox {
    /// Starts to write on `link`. A failure ends the link for both directions, and the
    /// thread that reads it says so.
    pub(crate) fn open(link: UnixStream) -> io::Result<Self> {
        link.set_write_timeout(Some(UNREAD))?;
        let (sender, frames) = mpsc::channel::<(Frame, Option<Held>)>();
        thread::Builder::new()
            .name("sync-writer".to_owned())
            .spawn(move || {
                for (frame, held) in frames {
                    // The other end counts its call as over once it has read this.
                    drop(held);
                    if let Err(error) = frame.write(&link) {
                        tracing::debug!(%error, "the other end of the link reads no more");
                        break;
                    }
                }
                // Fails when the link is already over.
                let _ = link.shutdown(Shutdown::Both);
            })?;
        Ok(Self(sender))
    }

    pub(crate) fn send(&self, frame: Frame) {
        self.send_after(frame, None);
    }

    /// Sends the answer to what `held` stands for.
    pub(crate) fn send_after(&self, frame: Frame, held: Option<Held>) {
        // Refused once the link is over, which the thread that reads it tells.
        let _ = self.0.send((frame, held));
    }
}

/// The questions that wait for their answer. A question that is given up stays until its
/// answer comes, so that a late answer is told from one to nothing.
pub(crate) struct Pending<W> {
    /// `None` once the link is over.
    waiting: Mutex<Option<Waiting<W>>>,
    limit: usize,
}

struct Waiting<W> {
    last: u64,
    waiters: HashMap<u64, W>,
}

impl<W> Pending<W> {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            waiting: Mutex::new(Some(Waiting {
                last: 0,
                waiters: HashMap::new(),
            })),
            limit,
        }
    }

    /// The number of a new question; `None` once the link is over, or with too many already.
    pub(crate) fn add(&self, waiter: W) -> Option<u64> {
        let mut waiting = lock(&self.waiting);
        let waiting = waiting.as_mut()?;
        if waiting.waiters.len() >= self.limit {
            return None;
        }
        waiting.last += 1;
        waiting.waiters.insert(waiting.last, waiter);
        Some(waiting.last)
    }

    /// Who waits for the answer `id`, once.
    pub(crate) fn take(&self, id: u64) -> Option<W> {
        lock(&self.waiting).as_mut()?.waiters.remove(&id)
    }

    /// Drops all who wait, and refuses others.
    pub(crate) fn end(&self) {
        *lock(&self.waiting) = None;
    }
}

/// How much is asked of the shell at present. The program waits for room before it asks more,
/// and the shell ends the link of one that does not.
#[derive(Default)]
pub(crate) struct Load {
    now: Mutex<Amount>,
    less: Condvar,
}

#[derive(Default)]
struct Amount {
    calls: usize,
    asks: usize,
    bytes: usize,
    is_over: bool,
}

/// A part of a [`Load`], until it is dropped.
pub(crate) struct Held {
    load: Arc<Load>,
    kind: Kind,
    size: usize,
}

impl Load {
    /// Takes room for `frame` if there is some.
    pub(crate) fn hold(self: &Arc<Self>, frame: &Frame) -> Option<Held> {
        self.hold_in(&mut lock(&self.now), frame)
    }

    /// Waits for room for `frame`; `None` once the link is over.
    pub(crate) fn wait(self: &Arc<Self>, frame: &Frame) -> Option<Held> {
        let mut now = lock(&self.now);
        loop {
            if now.is_over {
                return None;
            }
            if let Some(held) = self.hold_in(&mut now, frame) {
                return Some(held);
            }
            now = self.less.wait(now).unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub(crate) fn end(&self) {
        lock(&self.now).is_over = true;
        self.less.notify_all();
    }

    fn hold_in(self: &Arc<Self>, now: &mut Amount, frame: &Frame) -> Option<Held> {
        let size = frame.size();
        let (count, limit) = now.count(frame.kind);
        if *count >= limit || now.bytes + size > BYTES_AT_ONCE {
            return None;
        }
        *now.count(frame.kind).0 += 1;
        now.bytes += size;
        Some(Held {
            load: Arc::clone(self),
            kind: frame.kind,
            size,
        })
    }
}

impl Amount {
    fn count(&mut self, kind: Kind) -> (&mut usize, usize) {
        match kind {
            Kind::Ask => (&mut self.asks, ASKS_AT_ONCE),
            _ => (&mut self.calls, CALLS_AT_ONCE),
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut now = lock(&self.load.now);
        *now.count(self.kind).0 -= 1;
        now.bytes -= self.size;
        drop(now);
        self.load.less.notify_all();
    }
}

/// The next frame, unless it does not come within `limit`.
pub(crate) fn read_within(
    link: &UnixStream,
    reader: End,
    limit: Option<Duration>,
) -> Result<Frame, FrameError> {
    if limit.is_some_and(|limit| limit.is_zero()) {
        return Err(FrameError::TimedOut);
    }
    link.set_read_timeout(limit)?;
    Frame::read(link, reader).map_err(|error| match error {
        FrameError::Io(error) if error.kind() == io::ErrorKind::WouldBlock => FrameError::TimedOut,
        error => error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_load_has_room_again_once_something_is_over() -> TestResult {
        let load = Arc::new(Load::default());
        let call = Frame::new(Kind::Call, 1, &"overview")?;
        let ask = Frame::new(Kind::Ask, 1, &"ask")?;
        let mut held = Vec::new();
        while let Some(more) = load.hold(&call) {
            held.push(more);
        }
        assert_eq!(held.len(), CALLS_AT_ONCE);
        let asks: Vec<_> = std::iter::from_fn(|| load.hold(&ask)).collect();
        assert_eq!(asks.len(), ASKS_AT_ONCE, "calls leave room for asks");
        let waiter = thread::spawn({
            let load = Arc::clone(&load);
            move || load.wait(&call).is_some()
        });
        held.pop();
        assert!(waiter.join().map_err(|_| "the waiter failed")?);
        Ok(())
    }

    #[test]
    fn the_largest_calls_come_one_after_the_other() -> TestResult {
        let load = Arc::new(Load::default());
        let text = "a".repeat(34 << 20);
        let call = Frame::new(Kind::Call, 1, &text)?;
        let first = load.hold(&call);
        assert!(first.is_some());
        assert!(load.hold(&call).is_none());
        load.end();
        assert!(
            load.wait(&call).is_none(),
            "nobody waits for a link that is over"
        );
        Ok(())
    }

    #[test]
    fn a_question_has_one_answer() -> TestResult {
        let pending = Pending::new(2);
        let id = pending.add("first").ok_or("no room")?;
        pending.add("second").ok_or("no room")?;
        assert_eq!(pending.add("third"), None);
        assert_eq!(pending.take(id), Some("first"));
        assert_eq!(pending.take(id), None);
        pending.end();
        assert_eq!(pending.add("fourth"), None);
        Ok(())
    }
}
