//! Rumble: what the game asks of each player's motors, and what the
//! controller is told.
//!
//! A game sets the strength of two motors per player. [`Rumble`] keeps that
//! request apart from what the controller is told, which is the request only
//! while vibration is on and the game runs, and silence otherwise; a
//! controller is told when that changes, never per frame.
//!
//! Telling a controller is a force-feedback ioctl, which on a virtual
//! gamepad waits until its owner answers, and the engine never waits on a
//! controller. [`Rumble`] therefore only decides, and sends what changed to a
//! thread that owns the motors and applies it, only the latest state of each
//! player if several are waiting.

use std::{
    collections::HashSet,
    io,
    os::fd::AsFd,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use evdev::{
    FFEffect, FFEffectCode, FFEffectData, FFEffectKind, FFReplay, FFTrigger, raw_stream::RawDevice,
};
use tracing::{debug, warn};

/// How strongly the two motors of a controller turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Strength {
    /// The heavy motor.
    pub strong: u16,
    /// The light motor.
    pub weak: u16,
}

impl Strength {
    const SILENT: Strength = Strength { strong: 0, weak: 0 };
}

/// One of the two motors of a controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motor {
    Strong,
    Weak,
}

/// The motors of one controller.
pub trait Actuator {
    /// Turns the motors at `strength` until the next call.
    fn play(&mut self, strength: Strength) -> io::Result<()>;
    /// Turns the motors off.
    fn stop(&mut self) -> io::Result<()>;
}

/// What [`Rumble`] tells the rumble thread. Messages are applied in order.
#[derive(Debug, PartialEq, Eq)]
pub enum Message<A> {
    /// A controller that can vibrate took `slot`, silent.
    Join { slot: usize, actuator: A },
    /// The controller of `slot` left. Its actuator is dropped, which turns
    /// the motors off.
    Leave { slot: usize },
    /// The motors of `slot` should turn at `strength`.
    Set { slot: usize, strength: Strength },
}

/// The rumble of every player, by slot.
pub struct Rumble<A> {
    enabled: bool,
    paused: bool,
    players: Vec<Option<Player>>,
    /// Closing it ends the rumble thread once its backlog is applied and
    /// every actuator dropped, which turns every motor off. Nothing waits
    /// for that: a controller stuck in an ioctl never holds the engine, and
    /// the effects die with the process's descriptors in any case.
    commands: Sender<Message<A>>,
}

struct Player {
    /// Whether the controller has motors that work.
    vibrates: bool,
    /// What the game asked for.
    requested: Strength,
    /// What the rumble thread was told last.
    sent: Strength,
}

impl<A: Actuator + Send + 'static> Rumble<A> {
    /// No player, and the rumble thread; vibration is on or off as the
    /// setting says, and the game runs.
    pub fn spawn(enabled: bool) -> io::Result<Self> {
        let (commands, backlog) = mpsc::channel();
        thread::Builder::new()
            .name("hearth-rumble".into())
            .spawn(move || run(&backlog))?;
        Ok(Self::new(enabled, commands))
    }
}

impl<A> Rumble<A> {
    /// No player; vibration is on or off as the setting says, and the game
    /// runs. Decisions are sent to `commands`.
    fn new(enabled: bool, commands: Sender<Message<A>>) -> Self {
        Self {
            enabled,
            paused: false,
            players: Vec::new(),
            commands,
        }
    }

    /// Whether the setting lets games make controllers vibrate.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Turning vibration off silences every controller; turning it on gives
    /// each the game's request again.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.sync_all();
    }

    /// A paused game silences every controller; its requests stay, and
    /// apply again when it runs.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        self.sync_all();
    }

    /// A controller took `slot`, silent until the game asks for rumble.
    /// `actuator` is `None` when it cannot vibrate.
    pub fn join(&mut self, slot: usize, actuator: Option<A>) {
        if self.players.len() <= slot {
            self.players.resize_with(slot + 1, || None);
        }
        self.players[slot] = Some(Player {
            vibrates: actuator.is_some(),
            requested: Strength::SILENT,
            sent: Strength::SILENT,
        });
        if let Some(actuator) = actuator {
            self.send(Message::Join { slot, actuator });
        }
    }

    /// The controller of `slot` left: it is silenced, and the game's
    /// request for the slot is forgotten.
    pub fn leave(&mut self, slot: usize) {
        let Some(player) = self.players.get_mut(slot).and_then(Option::take) else {
            return;
        };
        if player.vibrates {
            self.send(Message::Leave { slot });
        }
    }

    /// The game sets one motor of player `port`. Returns whether that
    /// player's controller can vibrate, whatever the setting says.
    pub fn set(&mut self, port: usize, motor: Motor, strength: u16) -> bool {
        let audible = self.audible();
        let Some(player) = self.players.get_mut(port).and_then(Option::as_mut) else {
            return false;
        };
        if !player.vibrates {
            return false;
        }
        match motor {
            Motor::Strong => player.requested.strong = strength,
            Motor::Weak => player.requested.weak = strength,
        }
        if let Some(message) = player.sync(port, audible) {
            self.send(message);
        }
        true
    }

    fn audible(&self) -> bool {
        self.enabled && !self.paused
    }

    fn sync_all(&mut self) {
        let audible = self.audible();
        let messages: Vec<_> = self
            .players
            .iter_mut()
            .enumerate()
            .filter_map(|(slot, player)| player.as_mut()?.sync(slot, audible))
            .collect();
        for message in messages {
            self.send(message);
        }
    }

    /// Never waits: the thread that applies it has an unbounded queue.
    fn send(&self, message: Message<A>) {
        if self.commands.send(message).is_err() {
            debug!("the rumble thread is gone");
        }
    }
}

impl Player {
    /// What the rumble thread should be told now, if that is not what it
    /// was told last.
    fn sync<A>(&mut self, slot: usize, audible: bool) -> Option<Message<A>> {
        if !self.vibrates {
            return None;
        }
        let strength = if audible {
            self.requested
        } else {
            Strength::SILENT
        };
        if strength == self.sent {
            return None;
        }
        self.sent = strength;
        Some(Message::Set { slot, strength })
    }
}

/// The rumble thread: applies what it is sent until every sender is gone,
/// then drops the actuators.
fn run<A: Actuator>(backlog: &Receiver<Message<A>>) {
    let mut motors = Motors::new();
    while let Ok(message) = backlog.recv() {
        motors.handle(message);
        // Everything that queued up while a controller answered is folded
        // in before anything is written: only the latest state of a player
        // is worth a write.
        while let Ok(message) = backlog.try_recv() {
            motors.handle(message);
        }
        motors.apply();
    }
}

/// The actuators of the rumble thread, by slot.
struct Motors<A> {
    slots: Vec<Option<Slot<A>>>,
}

struct Slot<A> {
    /// `None` once the controller is gone for good.
    actuator: Option<A>,
    /// What the controller should do.
    wanted: Strength,
    /// What the controller was told last, successfully.
    applied: Strength,
    /// Whether `wanted` changed since it was last tried.
    changed: bool,
    /// The kinds of error already logged for this controller.
    logged: HashSet<io::ErrorKind>,
}

impl<A: Actuator> Motors<A> {
    fn new() -> Self {
        Self { slots: Vec::new() }
    }

    fn handle(&mut self, message: Message<A>) {
        match message {
            Message::Join { slot, actuator } => {
                if self.slots.len() <= slot {
                    self.slots.resize_with(slot + 1, || None);
                }
                self.slots[slot] = Some(Slot {
                    actuator: Some(actuator),
                    wanted: Strength::SILENT,
                    applied: Strength::SILENT,
                    changed: false,
                    logged: HashSet::new(),
                });
            }
            Message::Leave { slot } => {
                if let Some(entry) = self.slots.get_mut(slot) {
                    *entry = None;
                }
            }
            Message::Set { slot, strength } => {
                if let Some(Some(slot)) = self.slots.get_mut(slot) {
                    slot.wanted = strength;
                    slot.changed = true;
                }
            }
        }
    }

    /// Tells every controller whose state changed what it should do now.
    fn apply(&mut self) {
        for (number, slot) in self.slots.iter_mut().enumerate() {
            if let Some(slot) = slot {
                slot.apply(number);
            }
        }
    }
}

impl<A: Actuator> Slot<A> {
    /// A controller that is gone is given up on, keeping its slot; any other
    /// failure is logged, once per kind, and tried again at the next change.
    fn apply(&mut self, number: usize) {
        if !std::mem::take(&mut self.changed) || self.wanted == self.applied {
            return;
        }
        let Some(actuator) = &mut self.actuator else {
            return;
        };
        let told = if self.wanted == Strength::SILENT {
            actuator.stop()
        } else {
            actuator.play(self.wanted)
        };
        match told {
            Ok(()) => self.applied = self.wanted,
            Err(error) if is_gone(&error) => {
                debug!("player {}: no more rumble: {error}", number + 1);
                self.actuator = None;
            }
            Err(error) => {
                if self.logged.insert(error.kind()) {
                    warn!("player {}: cannot set the rumble: {error}", number + 1);
                }
            }
        }
    }
}

/// Whether `error` says the controller is not there any more.
fn is_gone(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::ENODEV | libc::EBADF))
}

/// Whether `device` can play `FF_RUMBLE` effects.
pub fn supports_rumble(device: &RawDevice) -> bool {
    device
        .supported_ff()
        .is_some_and(|effects| effects.contains(FFEffectCode::FF_RUMBLE))
}

/// The motors of a controller, driven with one `FF_RUMBLE` effect.
pub struct Evdev {
    /// Dropped first: dropping the effect erases it from the controller,
    /// which turns the motors off, before the device goes away.
    effect: Option<FFEffect>,
    /// Whether `effect` is playing.
    playing: bool,
    device: RawDevice,
}

impl Evdev {
    /// The motors of the controller `device` reads, through a handle of
    /// their own, which is open for writing. `device` must support
    /// [`supports_rumble`].
    pub fn open(device: &RawDevice) -> io::Result<Evdev> {
        let fd = device.as_fd().try_clone_to_owned()?;
        Ok(Evdev {
            effect: None,
            playing: false,
            device: RawDevice::from_fd(fd)?,
        })
    }
}

impl Actuator for Evdev {
    fn play(&mut self, strength: Strength) -> io::Result<()> {
        let data = effect_data(strength);
        let effect = match &mut self.effect {
            Some(effect) => {
                effect.update(data)?;
                effect
            }
            None => self.effect.insert(self.device.upload_ff_effect(data)?),
        };
        // Played again after a change too: InputPlumber hands the new strength to the motors
        // of some controllers only then.
        effect.play(1)?;
        self.playing = true;
        Ok(())
    }

    fn stop(&mut self) -> io::Result<()> {
        if let Some(effect) = &mut self.effect
            && self.playing
        {
            effect.stop()?;
            self.playing = false;
        }
        Ok(())
    }
}

/// The effect that turns the motors at `strength`: with no length, it plays
/// until it is stopped.
fn effect_data(strength: Strength) -> FFEffectData {
    FFEffectData {
        direction: 0,
        trigger: FFTrigger::default(),
        replay: FFReplay::default(),
        kind: FFEffectKind::Rumble {
            strong_magnitude: strength.strong,
            weak_magnitude: strength.weak,
        },
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Call {
        Play(Strength),
        Stop,
        Dropped,
    }

    /// What a [`Fake`] was told, and what it should fail with.
    #[derive(Clone, Default)]
    struct Probe {
        calls: Arc<Mutex<Vec<Call>>>,
        /// The error number every call fails with.
        failing: Arc<Mutex<Option<i32>>>,
    }

    fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    impl Probe {
        fn motors(&self) -> Fake {
            Fake(self.clone())
        }

        fn calls(&self) -> Vec<Call> {
            locked(&self.calls).clone()
        }

        fn fail_with(&self, errno: Option<i32>) {
            *locked(&self.failing) = errno;
        }
    }

    /// A controller that records what it is told.
    struct Fake(Probe);

    impl Fake {
        fn record(&self, call: Call) -> io::Result<()> {
            if let Some(errno) = *locked(&self.0.failing) {
                return Err(io::Error::from_raw_os_error(errno));
            }
            locked(&self.0.calls).push(call);
            Ok(())
        }
    }

    impl Actuator for Fake {
        fn play(&mut self, strength: Strength) -> io::Result<()> {
            self.record(Call::Play(strength))
        }

        fn stop(&mut self) -> io::Result<()> {
            self.record(Call::Stop)
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            locked(&self.0.calls).push(Call::Dropped);
        }
    }

    fn strength(strong: u16, weak: u16) -> Strength {
        Strength { strong, weak }
    }

    fn set(slot: usize, strong: u16, weak: u16) -> Message<()> {
        Message::Set {
            slot,
            strength: strength(strong, weak),
        }
    }

    /// The decisions of a [`Rumble`], without the thread that applies them.
    struct Policy {
        rumble: Rumble<()>,
        decided: Receiver<Message<()>>,
    }

    impl Policy {
        fn new(enabled: bool) -> Self {
            let (commands, decided) = mpsc::channel();
            Self {
                rumble: Rumble::new(enabled, commands),
                decided,
            }
        }

        /// A player in slot 0 whose controller vibrates.
        fn with_player() -> Self {
            let mut policy = Self::new(true);
            policy.rumble.join(0, Some(()));
            policy.take();
            policy
        }

        fn take(&self) -> Vec<Message<()>> {
            self.decided.try_iter().collect()
        }
    }

    #[test]
    fn the_motors_of_a_player_follow_the_game() {
        let mut policy = Policy::with_player();
        assert!(policy.rumble.set(0, Motor::Strong, 1000));
        assert!(policy.rumble.set(0, Motor::Weak, 20));
        assert!(policy.rumble.set(0, Motor::Strong, 0));
        assert!(policy.rumble.set(0, Motor::Weak, 0));
        assert_eq!(
            policy.take(),
            [
                set(0, 1000, 0),
                set(0, 1000, 20),
                set(0, 0, 20),
                set(0, 0, 0)
            ]
        );
    }

    #[test]
    fn a_request_that_changes_nothing_sends_nothing() {
        let mut policy = Policy::with_player();
        policy.rumble.set(0, Motor::Strong, 0);
        assert!(policy.take().is_empty(), "silence is already what it does");
        policy.rumble.set(0, Motor::Strong, 7);
        policy.rumble.set(0, Motor::Strong, 7);
        policy.rumble.set(0, Motor::Weak, 0);
        assert_eq!(policy.take(), [set(0, 7, 0)]);
    }

    #[test]
    fn players_rumble_on_their_own() {
        let mut policy = Policy::with_player();
        policy.rumble.join(2, Some(()));
        policy.take();
        policy.rumble.set(2, Motor::Weak, 9);
        assert_eq!(policy.take(), [set(2, 0, 9)]);
    }

    #[test]
    fn a_port_without_a_controller_that_vibrates_is_refused() {
        let mut policy = Policy::new(true);
        policy.rumble.join(1, None);
        assert!(!policy.rumble.set(0, Motor::Strong, 1), "no player");
        assert!(!policy.rumble.set(1, Motor::Strong, 1), "no motors");
        assert!(!policy.rumble.set(9, Motor::Strong, 1), "no such slot");
        assert!(policy.take().is_empty());
    }

    #[test]
    fn pausing_silences_and_resuming_restores_the_request() {
        let mut policy = Policy::with_player();
        policy.rumble.set(0, Motor::Strong, 5);
        policy.take();
        policy.rumble.set_paused(true);
        policy.rumble.set_paused(true);
        assert_eq!(policy.take(), [set(0, 0, 0)]);
        policy.rumble.set_paused(false);
        assert_eq!(policy.take(), [set(0, 5, 0)]);
    }

    #[test]
    fn turning_vibration_off_silences_until_it_is_turned_on() {
        let mut policy = Policy::with_player();
        policy.rumble.set(0, Motor::Weak, 5);
        policy.take();
        policy.rumble.set_enabled(false);
        assert!(!policy.rumble.enabled());
        assert_eq!(policy.take(), [set(0, 0, 0)]);
        assert!(
            policy.rumble.set(0, Motor::Strong, 8),
            "the game is not told"
        );
        assert!(policy.take().is_empty());
        policy.rumble.set_enabled(true);
        assert_eq!(policy.take(), [set(0, 8, 5)]);
    }

    #[test]
    fn a_game_that_starts_with_vibration_off_is_silent() {
        let mut policy = Policy::new(false);
        policy.rumble.join(0, Some(()));
        policy.take();
        policy.rumble.set(0, Motor::Strong, 5);
        assert!(policy.take().is_empty());
    }

    #[test]
    fn it_stays_silent_while_paused_and_off() {
        let mut policy = Policy::with_player();
        policy.rumble.set_paused(true);
        policy.rumble.set_enabled(false);
        policy.rumble.set(0, Motor::Strong, 5);
        policy.rumble.set_paused(false);
        assert!(policy.take().is_empty());
        policy.rumble.set_enabled(true);
        assert_eq!(policy.take(), [set(0, 5, 0)]);
    }

    #[test]
    fn a_controller_that_leaves_is_dropped_and_its_slot_starts_silent() {
        let mut policy = Policy::with_player();
        policy.rumble.set(0, Motor::Strong, 5);
        policy.take();
        policy.rumble.leave(0);
        assert_eq!(policy.take(), [Message::Leave { slot: 0 }]);
        assert!(
            !policy.rumble.set(0, Motor::Strong, 5),
            "nobody holds the slot"
        );

        policy.rumble.join(0, Some(()));
        policy.take();
        policy.rumble.set_paused(true);
        policy.rumble.set_paused(false);
        assert!(policy.take().is_empty(), "the old request is forgotten");
    }

    #[test]
    fn a_controller_that_cannot_vibrate_sends_nothing_when_it_leaves() {
        let mut policy = Policy::new(true);
        policy.rumble.join(0, None);
        policy.rumble.leave(0);
        assert!(policy.take().is_empty());
    }

    fn joined(probe: &Probe) -> Motors<Fake> {
        let mut motors = Motors::new();
        motors.handle(Message::Join {
            slot: 0,
            actuator: probe.motors(),
        });
        motors
    }

    fn handle(motors: &mut Motors<Fake>, slot: usize, strong: u16, weak: u16) {
        motors.handle(Message::Set {
            slot,
            strength: strength(strong, weak),
        });
    }

    #[test]
    fn a_backlog_applies_the_latest_state_of_each_slot() {
        let first = Probe::default();
        let second = Probe::default();
        let mut motors = joined(&first);
        motors.handle(Message::Join {
            slot: 1,
            actuator: second.motors(),
        });
        handle(&mut motors, 0, 1, 1);
        handle(&mut motors, 0, 2, 2);
        handle(&mut motors, 1, 9, 9);
        handle(&mut motors, 0, 3, 0);
        handle(&mut motors, 1, 0, 0);
        motors.apply();
        assert_eq!(first.calls(), [Call::Play(strength(3, 0))]);
        assert!(second.calls().is_empty(), "back to silent: nothing to say");
    }

    #[test]
    fn a_state_is_applied_once() {
        let fake = Probe::default();
        let mut motors = joined(&fake);
        handle(&mut motors, 0, 4, 0);
        motors.apply();
        motors.apply();
        handle(&mut motors, 0, 4, 0);
        motors.apply();
        handle(&mut motors, 0, 0, 0);
        motors.apply();
        assert_eq!(fake.calls(), [Call::Play(strength(4, 0)), Call::Stop]);
    }

    #[test]
    fn a_slot_that_left_is_dropped_and_what_waited_for_it_is_ignored() {
        let fake = Probe::default();
        let mut motors = joined(&fake);
        handle(&mut motors, 0, 4, 0);
        motors.handle(Message::Leave { slot: 0 });
        handle(&mut motors, 0, 5, 0);
        motors.apply();
        assert_eq!(fake.calls(), [Call::Dropped]);
    }

    #[test]
    fn a_controller_that_is_gone_is_given_up_on() {
        for errno in [libc::ENODEV, libc::EBADF] {
            let fake = Probe::default();
            let mut motors = joined(&fake);
            fake.fail_with(Some(errno));
            handle(&mut motors, 0, 5, 0);
            motors.apply();
            fake.fail_with(None);
            handle(&mut motors, 0, 6, 0);
            motors.apply();
            assert_eq!(fake.calls(), [Call::Dropped], "errno {errno}");
        }
    }

    #[test]
    fn a_controller_that_fails_otherwise_is_tried_again_at_the_next_change() {
        let fake = Probe::default();
        let mut motors = joined(&fake);
        fake.fail_with(Some(libc::EIO));
        handle(&mut motors, 0, 5, 0);
        motors.apply();
        motors.apply();
        assert!(fake.calls().is_empty());
        fake.fail_with(None);
        handle(&mut motors, 0, 6, 0);
        motors.apply();
        assert_eq!(fake.calls(), [Call::Play(strength(6, 0))]);
    }

    #[test]
    fn an_error_is_logged_once_per_kind() {
        let fake = Probe::default();
        let mut motors = joined(&fake);
        for (errno, logged) in [(libc::EIO, 1), (libc::EIO, 1), (libc::EPERM, 2)] {
            fake.fail_with(Some(errno));
            handle(&mut motors, 0, 5, 0);
            motors.apply();
            let Some(Some(slot)) = motors.slots.first() else {
                panic!("the slot is gone");
            };
            assert_eq!(slot.logged.len(), logged, "errno {errno}");
        }
    }

    #[test]
    fn the_thread_applies_what_it_is_sent_and_drops_the_motors_at_the_end() -> io::Result<()> {
        let fake = Probe::default();
        let mut rumble = Rumble::spawn(true)?;
        rumble.join(0, Some(fake.motors()));
        rumble.set(0, Motor::Strong, 7);
        drop(rumble);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !fake.calls().contains(&Call::Dropped) && std::time::Instant::now() < deadline {
            thread::sleep(std::time::Duration::from_millis(5));
        }
        let calls = fake.calls();
        assert_eq!(calls.last(), Some(&Call::Dropped));
        assert!(calls.contains(&Call::Play(strength(7, 0))), "{calls:?}");
        Ok(())
    }

    #[test]
    fn the_effect_carries_both_magnitudes_and_has_no_end() {
        let data = effect_data(strength(0xffff, 0x1234));
        assert_eq!(
            data.kind,
            FFEffectKind::Rumble {
                strong_magnitude: 0xffff,
                weak_magnitude: 0x1234,
            }
        );
        assert_eq!(
            data.replay,
            FFReplay {
                length: 0,
                delay: 0
            }
        );
        assert_eq!(FFEffectCode::from(data.kind), FFEffectCode::FF_RUMBLE);
    }
}
