//! What the motors of a gamepad are to do, from the effects that its reader
//! uploads and plays: the kernel leaves their timing to the driver.

use std::time::{Duration, Instant};

use hearth_remote_pad::Vibration;

/// How many effects a gamepad holds, as the kernel's Xbox driver.
pub const EFFECTS: usize = 16;

/// A rumble, as `ff_effect` describes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effect {
    pub vibration: Vibration,
    /// Before the motors turn, each time it is played.
    pub delay: Duration,
    /// Without a length, they turn until the effect is stopped.
    pub length: Option<Duration>,
}

/// What the reader of a gamepad asks of its motors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Demand {
    Upload(usize, Effect),
    Erase(usize),
    /// Plays an effect that many times over; none stops it.
    Play(usize, u32),
}

#[derive(Debug, Clone, Copy)]
struct Slot {
    effect: Effect,
    times: u32,
    since: Instant,
}

impl Slot {
    /// Whether the motors turn at `now`, and when that changes by itself.
    fn at(&self, now: Instant) -> (bool, Option<Instant>) {
        if self.times == 0 {
            return (false, None);
        }
        let elapsed = now.saturating_duration_since(self.since);
        let delay = self.effect.delay;
        let Some(length) = self.effect.length else {
            let turns = elapsed >= delay;
            return (turns, (!turns).then(|| self.since + delay));
        };
        let period = delay + length;
        let Some(played) = (elapsed.as_nanos().checked_div(period.as_nanos()))
            .and_then(|played| u32::try_from(played).ok())
            .filter(|played| *played < self.times)
        else {
            return (false, None);
        };
        let start = period * played;
        let turns = elapsed - start >= delay;
        let change = start + if turns { period } else { delay };
        (turns, Some(self.since + change))
    }
}

#[derive(Debug, Default)]
pub struct Motors {
    effects: [Option<Slot>; EFFECTS],
}

impl Motors {
    /// Takes a demand; one about an effect that is not there does nothing.
    pub fn demand(&mut self, demand: Demand, now: Instant) {
        match demand {
            Demand::Upload(id, effect) => {
                if let Some(slot) = self.effects.get_mut(id) {
                    // One that is playing starts again as it is now.
                    let times = slot.map_or(0, |slot| slot.times);
                    *slot = Some(Slot {
                        effect,
                        times,
                        since: now,
                    });
                }
            }
            Demand::Erase(id) => {
                if let Some(slot) = self.effects.get_mut(id) {
                    *slot = None;
                }
            }
            Demand::Play(id, times) => {
                if let Some(Some(slot)) = self.effects.get_mut(id) {
                    slot.times = times;
                    slot.since = now;
                }
            }
        }
    }

    /// The effects played at `now`, together, and when that changes by itself.
    pub fn at(&self, now: Instant) -> (Vibration, Option<Instant>) {
        let mut vibration = Vibration::default();
        let mut next: Option<Instant> = None;
        for slot in self.effects.iter().flatten() {
            let (turns, change) = slot.at(now);
            if turns {
                let effect = slot.effect.vibration;
                vibration.strong = vibration.strong.saturating_add(effect.strong);
                vibration.weak = vibration.weak.saturating_add(effect.weak);
            }
            next = next.into_iter().chain(change).min();
        }
        (vibration, next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STILL: Vibration = Vibration { strong: 0, weak: 0 };

    fn ms(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    fn effect(strong: u16, weak: u16, delay: u64, length: u64) -> Effect {
        Effect {
            vibration: Vibration { strong, weak },
            delay: ms(delay),
            length: (length > 0).then(|| ms(length)),
        }
    }

    #[test]
    fn an_effect_turns_the_motors_for_its_length_after_its_delay() {
        let start = Instant::now();
        let mut motors = Motors::default();
        motors.demand(Demand::Upload(3, effect(500, 60, 10, 20)), start);
        assert_eq!(motors.at(start), (STILL, None), "it is not played yet");

        motors.demand(Demand::Play(3, 2), start);
        let turning = Vibration {
            strong: 500,
            weak: 60,
        };
        for (at, expected, change) in [
            (0, STILL, Some(10)),
            (10, turning, Some(30)),
            (29, turning, Some(30)),
            (30, STILL, Some(40)),
            (40, turning, Some(60)),
            (60, STILL, None),
            (1000, STILL, None),
        ] {
            assert_eq!(
                motors.at(start + ms(at)),
                (expected, change.map(|change| start + ms(change))),
                "after {at} ms"
            );
        }
    }

    #[test]
    fn an_effect_without_a_length_lasts_until_it_is_stopped_or_erased() {
        let start = Instant::now();
        let mut motors = Motors::default();
        let turning = effect(1, 2, 0, 0);
        motors.demand(Demand::Upload(0, turning), start);
        motors.demand(Demand::Play(0, 1), start);
        let later = start + ms(3_600_000);
        assert_eq!(motors.at(later), (turning.vibration, None));
        motors.demand(Demand::Play(0, 0), later);
        assert_eq!(motors.at(later), (STILL, None));
        motors.demand(Demand::Play(0, 1), later);
        motors.demand(Demand::Erase(0), later);
        assert_eq!(motors.at(later), (STILL, None));
        motors.demand(Demand::Play(0, 1), later);
        assert_eq!(motors.at(later), (STILL, None));
    }

    #[test]
    fn a_new_strength_reaches_an_effect_that_is_playing() {
        let start = Instant::now();
        let mut motors = Motors::default();
        motors.demand(Demand::Upload(0, effect(1, 1, 0, 50)), start);
        motors.demand(Demand::Play(0, 1), start);
        let stronger = effect(9, 9, 0, 50);
        motors.demand(Demand::Upload(0, stronger), start + ms(40));
        assert_eq!(
            motors.at(start + ms(60)),
            (stronger.vibration, Some(start + ms(90)))
        );
    }

    #[test]
    fn effects_add_up_to_full_strength_at_most() {
        let start = Instant::now();
        let mut motors = Motors::default();
        for id in 0..2 {
            motors.demand(Demand::Upload(id, effect(0xc000, 0x1000, 0, 0)), start);
            motors.demand(Demand::Play(id, 1), start);
        }
        let expected = Vibration {
            strong: 0xffff,
            weak: 0x2000,
        };
        assert_eq!(motors.at(start), (expected, None));
    }

    #[test]
    fn effects_out_of_range_and_empty_ones_are_harmless() {
        let start = Instant::now();
        let mut motors = Motors::default();
        motors.demand(Demand::Upload(EFFECTS, effect(1, 1, 0, 0)), start);
        motors.demand(Demand::Play(EFFECTS, 1), start);
        let nothing = Effect {
            length: Some(Duration::ZERO),
            ..effect(1, 1, 0, 0)
        };
        motors.demand(Demand::Upload(0, nothing), start);
        motors.demand(Demand::Play(0, u32::MAX), start);
        let (_, change) = motors.at(start + ms(5));
        assert_eq!(change, None);
    }
}
