//! The console left alone: the picture dims, the displays turn off, then the
//! console goes to sleep (`docs/design/lifecycle.md`, "Idle").

use std::collections::BTreeMap;

use crate::settings::ScreenOff;

/// The picture dims this long before the displays turn off.
pub const DIM_LEAD_MS: u64 = 30_000;
const MINUTE_MS: u64 = 60_000;

/// How a display shows its picture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Light {
    #[default]
    Lit,
    Dimmed,
    Off,
}

/// A change of a display's light.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LightChange {
    pub display: u32,
    pub light: Light,
    /// Whether the player came back to a dimmed picture, which returns sooner
    /// than a display turns on.
    pub undimmed: bool,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Idle {
    /// The last activity; none while the timers do not run.
    since_ms: Option<u64>,
    /// The sleep does not count from before this.
    sleep_from_ms: u64,
    pub(super) light: Light,
    /// Whether the sleep was asked for since the last activity: a refusal is
    /// not followed by another request.
    pub(super) sleep_requested: bool,
    /// The light last asked of each enabled display.
    displays: BTreeMap<u32, Light>,
}

/// How long the timers run.
#[derive(Debug, Clone, Copy)]
pub(super) struct Delays {
    pub(super) screen_off: ScreenOff,
    /// None when the console does not sleep by itself.
    pub(super) sleep_minutes: Option<u16>,
}

/// When the timers fire next.
struct Deadlines {
    dim: Option<u64>,
    off: Option<u64>,
    sleep: Option<u64>,
}

impl Idle {
    /// Whether the picture is dimmed or off.
    pub(super) fn is_idle(&self) -> bool {
        self.light != Light::Lit
    }

    /// The player is there: the timers start again. Returns whether that ends
    /// the idle state.
    pub(super) fn activity(&mut self, now_ms: u64) -> bool {
        self.since_ms = Some(now_ms);
        self.sleep_requested = false;
        let was_idle = self.is_idle();
        self.light = Light::Lit;
        was_idle
    }

    /// The console goes to sleep: its displays turn off until the next activity.
    pub(super) fn sleep(&mut self) {
        self.light = Light::Off;
    }

    /// The sleep has its whole delay from now on: a write ended, whose result
    /// is to be seen, or another delay applies.
    pub(super) fn restart_sleep(&mut self, now_ms: u64) {
        self.sleep_from_ms = now_ms;
    }

    /// Runs the timers from now on, unless they run already.
    pub(super) fn run(&mut self, now_ms: u64) {
        self.since_ms.get_or_insert(now_ms);
    }

    /// Stops the timers, with the displays lit.
    pub(super) fn stop(&mut self) {
        self.since_ms = None;
        self.light = Light::Lit;
        self.sleep_requested = false;
    }

    fn deadlines(&self, delays: Delays) -> Deadlines {
        let after = |since_ms: Option<u64>, minutes: Option<u16>| {
            Some(since_ms? + u64::from(minutes?) * MINUTE_MS)
        };
        let off = after(self.since_ms, delays.screen_off.minutes());
        let unattended_ms = self
            .since_ms
            .map(|since_ms| since_ms.max(self.sleep_from_ms));
        Deadlines {
            dim: off.map(|off| off.saturating_sub(DIM_LEAD_MS)),
            off,
            sleep: after(unattended_ms, delays.sleep_minutes),
        }
    }

    pub(super) fn next_deadline_ms(&self, delays: Delays) -> Option<u64> {
        let Deadlines { dim, off, sleep } = self.deadlines(delays);
        let light = match self.light {
            Light::Lit => dim,
            Light::Dimmed => off,
            Light::Off => None,
        };
        let sleep = sleep.filter(|_| !self.sleep_requested);
        light.into_iter().chain(sleep).min()
    }

    /// Dims the picture and turns the displays off when it is time; returns
    /// whether it is time to sleep.
    pub(super) fn tick(&mut self, now_ms: u64, delays: Delays) -> bool {
        let Deadlines { dim, off, sleep } = self.deadlines(delays);
        let due = |at: Option<u64>| at.is_some_and(|at| at <= now_ms);
        if due(off) {
            self.light = Light::Off;
        } else if due(dim) {
            self.light = Light::Dimmed;
        }
        due(sleep) && !std::mem::replace(&mut self.sleep_requested, true)
    }

    /// Brings every one of the `enabled` displays to the light of the console:
    /// those whose light differs, and those enabled since.
    pub(super) fn light_displays(&mut self, enabled: &[u32]) -> Vec<LightChange> {
        self.displays.retain(|id, _| enabled.contains(id));
        let light = self.light;
        enabled
            .iter()
            .filter_map(|&display| {
                let before = self.displays.insert(display, light);
                (before != Some(light)).then_some(LightChange {
                    display,
                    light,
                    undimmed: light == Light::Lit && before == Some(Light::Dimmed),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delays(screen_off: ScreenOff, sleep_minutes: Option<u16>) -> Delays {
        Delays {
            screen_off,
            sleep_minutes,
        }
    }

    #[test]
    fn the_timers_count_from_the_last_activity() {
        let awake = delays(ScreenOff::TwoMinutes, None);
        let delays = delays(ScreenOff::TwoMinutes, Some(10));
        let mut idle = Idle::default();
        assert_eq!(idle.next_deadline_ms(delays), None);
        idle.run(MINUTE_MS);
        idle.run(2 * MINUTE_MS);
        assert!(!idle.activity(3 * MINUTE_MS));
        let dim = 5 * MINUTE_MS - DIM_LEAD_MS;
        assert_eq!(idle.next_deadline_ms(delays), Some(dim));
        assert!(!idle.tick(dim - 1, delays));
        assert_eq!(idle.light, Light::Lit);
        assert!(!idle.tick(dim, delays));
        assert_eq!(idle.light, Light::Dimmed);
        assert_eq!(idle.next_deadline_ms(delays), Some(5 * MINUTE_MS));
        assert!(!idle.tick(5 * MINUTE_MS, delays));
        assert_eq!(idle.light, Light::Off);
        let sleep = 13 * MINUTE_MS;
        assert_eq!(idle.next_deadline_ms(delays), Some(sleep));
        assert_eq!(idle.next_deadline_ms(awake), None);
        assert!(!idle.tick(sleep, awake));
        assert!(idle.tick(sleep, delays));
        assert!(!idle.tick(sleep + 1, delays), "asked for only once");
        assert_eq!(idle.next_deadline_ms(delays), None);
        assert!(idle.activity(sleep + 2));
        assert_eq!(idle.light, Light::Lit);
        assert!(idle.next_deadline_ms(delays).is_some());
    }

    #[test]
    fn never_stops_a_timer() {
        let mut idle = Idle::default();
        idle.run(0);
        let never = delays(ScreenOff::Never, None);
        assert_eq!(idle.next_deadline_ms(never), None);
        let sleep_only = delays(ScreenOff::Never, Some(60));
        assert_eq!(idle.next_deadline_ms(sleep_only), Some(60 * MINUTE_MS));
        assert!(idle.tick(60 * MINUTE_MS, sleep_only));
        assert_eq!(idle.light, Light::Lit);
    }

    #[test]
    fn displays_follow_the_light_of_the_console() {
        let change = |display, light, undimmed| LightChange {
            display,
            light,
            undimmed,
        };
        let mut idle = Idle::default();
        assert_eq!(idle.light_displays(&[1]), [change(1, Light::Lit, false)]);
        assert_eq!(idle.light_displays(&[1]), []);
        idle.light = Light::Dimmed;
        assert_eq!(
            idle.light_displays(&[1, 2]),
            [
                change(1, Light::Dimmed, false),
                change(2, Light::Dimmed, false)
            ]
        );
        assert_eq!(idle.light_displays(&[2]), []);
        idle.light = Light::Lit;
        assert_eq!(
            idle.light_displays(&[1, 2]),
            [change(1, Light::Lit, false), change(2, Light::Lit, true)]
        );
    }
}
