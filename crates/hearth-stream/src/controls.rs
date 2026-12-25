//! The states of controllers and fingers over a channel that loses some: each is sent whole,
//! again and again, and the newest counts.

use std::array;
use std::time::{Duration, Instant};

use crate::message::{CONTROLLERS, ControllerKind, ControllerState, State, Touches};

/// The controllers, then the fingers.
const SOURCES: usize = CONTROLLERS as usize + 1;
const TOUCHES: usize = CONTROLLERS as usize;

/// Between two messages after a change: one of them arrives.
const REPEAT: Duration = Duration::from_millis(20);
/// How long a change is repeated so.
const FRESH: Duration = Duration::from_millis(100);
/// Between two messages when nothing changes.
const KEEP: Duration = Duration::from_millis(250);
/// Between two messages while the other end confirms none: enough to find the link again.
const BLOCKED: Duration = Duration::from_millis(100);
/// Unconfirmed bytes that mean that the link is cut. Past about 4000 the channel would hold all
/// that comes, and still be delivering it long after the link is back.
const UNCONFIRMED: usize = 2048;
/// Between two changes that are sent: more often than any game looks.
const SHORTEST: Duration = Duration::from_millis(4);

/// How long a state counts without another: a player that is cut off holds nothing.
pub const EXPIRY: Duration = Duration::from_secs(1);

/// The states of one device, as it sends them.
pub(crate) struct Sender {
    sources: [Option<Source>; SOURCES],
    /// How many messages each had, for as long as the session lasts.
    numbers: [u32; SOURCES],
}

struct Source {
    state: State,
    changed: Instant,
    sent: Option<Instant>,
    next: Instant,
}

impl Sender {
    pub fn new() -> Self {
        Self {
            sources: array::from_fn(|_| None),
            numbers: [0; SOURCES],
        }
    }

    pub fn set(&mut self, now: Instant, state: State) {
        let Some(place) = self.sources.get_mut(source(&state)) else {
            return;
        };
        let sent = match place {
            Some(source) if source.state == state => return,
            Some(source) => source.sent,
            None => None,
        };
        *place = Some(Source {
            state,
            changed: now,
            sent,
            next: sent.map_or(now, |sent| now.max(sent + SHORTEST)),
        });
    }

    /// Stops sending the state of a controller.
    pub fn forget(&mut self, controller: u8) {
        if controller < CONTROLLERS {
            self.sources[usize::from(controller)] = None;
        }
    }

    /// The next message that is due, when the other end has not confirmed `unconfirmed` bytes.
    pub fn due(&mut self, now: Instant, unconfirmed: usize) -> Option<Vec<u8>> {
        let blocked = unconfirmed > UNCONFIRMED;
        for (source, number) in self.sources.iter_mut().zip(&mut self.numbers) {
            let Some(source) = source.as_mut().filter(|source| source.next <= now) else {
                continue;
            };
            if blocked && let Some(sent) = source.sent.filter(|&sent| now < sent + BLOCKED) {
                source.next = sent + BLOCKED;
                continue;
            }
            source.sent = Some(now);
            source.next = now
                + if now < source.changed + FRESH {
                    REPEAT
                } else {
                    KEEP
                };
            *number = number.wrapping_add(1);
            return Some(source.state.write(*number));
        }
        None
    }

    pub fn wake(&self) -> Option<Instant> {
        self.sources
            .iter()
            .flatten()
            .map(|source| source.next)
            .min()
    }
}

/// The states of one device, as the console knows them.
pub(crate) struct Receiver {
    controllers: [Option<ControllerKind>; CONTROLLERS as usize],
    /// The last message of each.
    numbers: [u32; SOURCES],
    /// Those that hold something, with when it was last said.
    held: [Option<Held>; SOURCES],
}

struct Held {
    state: State,
    said: Instant,
}

impl Receiver {
    pub fn new() -> Self {
        Self {
            controllers: [None; CONTROLLERS as usize],
            numbers: [0; SOURCES],
            held: array::from_fn(|_| None),
        }
    }

    /// Takes a controller. False if there is one already in its place.
    pub fn connect(&mut self, controller: u8, kind: ControllerKind) -> bool {
        match self.controllers.get_mut(usize::from(controller)) {
            Some(place @ None) => {
                *place = Some(kind);
                true
            }
            _ => false,
        }
    }

    /// False if there is no such controller.
    pub fn disconnect(&mut self, controller: u8) -> bool {
        let Some(place) = self.controllers.get_mut(usize::from(controller)) else {
            return false;
        };
        self.held[usize::from(controller)] = None;
        place.take().is_some()
    }

    pub fn is_connected(&self, controller: u8) -> bool {
        matches!(self.controllers.get(usize::from(controller)), Some(Some(_)))
    }

    /// Whether `state` changes anything: it is newer than what is known, and another.
    pub fn take(&mut self, now: Instant, state: State, number: u32) -> bool {
        let source = source(&state);
        if let State::Controller(controller, _) = state
            && !self.is_connected(controller)
        {
            return false;
        }
        if number <= self.numbers[source] {
            return false;
        }
        self.numbers[source] = number;
        let before = self.held[source].as_ref();
        let changes = before.map_or(state != at_rest(source), |held| held.state != state);
        self.held[source] = (state != at_rest(source)).then_some(Held { state, said: now });
        changes
    }

    /// The next one that was held for too long without a word, now at rest.
    pub fn expire(&mut self, now: Instant) -> Option<State> {
        let source = self
            .held
            .iter()
            .position(|held| held.as_ref().is_some_and(|held| now >= held.said + EXPIRY))?;
        self.held[source] = None;
        Some(at_rest(source))
    }

    pub fn wake(&self) -> Option<Instant> {
        let said = self.held.iter().flatten().map(|held| held.said).min()?;
        Some(said + EXPIRY)
    }
}

fn source(state: &State) -> usize {
    match state {
        State::Controller(controller, _) => usize::from(*controller),
        State::Touches(_) => TOUCHES,
    }
}

fn at_rest(source: usize) -> State {
    if source == TOUCHES {
        State::Touches(Touches::default())
    } else {
        // Below `CONTROLLERS`.
        State::Controller(source as u8, ControllerState::default())
    }
}
