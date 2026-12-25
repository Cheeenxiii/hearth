//! The console's battery, and the notices and the dialog it calls for
//! (`docs/design/feedback.md`, "Battery").

use super::notices::NoticeKind;
use super::{Direction, PowerRequest};

/// How long the dialog of a critical battery waits for the player.
pub(super) const CRITICAL_COUNT_MS: u64 = 60_000;

/// The battery, as UPower reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Battery {
    pub percent: u8,
    pub charge: Charge,
    pub warning: Warning,
}

/// The charge that the battery stops at, on a console where it can.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChargeLimit {
    pub is_on: bool,
    /// None when only the battery knows it.
    pub percent: Option<u8>,
}

impl Battery {
    /// Whether it runs down with less than `percent` left.
    pub(super) fn is_short_of(self, percent: u8) -> bool {
        self.charge == Charge::Discharging && self.percent < percent
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Charge {
    Discharging,
    /// The charger is connected, whether the battery fills yet or not.
    Charging,
    Full,
}

/// UPower's warning level: its thresholds are UPower's own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Warning {
    #[default]
    None,
    Low,
    Critical,
}

/// What a change of the battery does to its notice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Change {
    /// It shows, during a game too.
    Warn(NoticeKind),
    /// It shows but during a game, where the one before it only goes: what
    /// it said no longer holds.
    Tell(NoticeKind),
}

/// The battery, and what the player was told of it during this discharge.
#[derive(Debug, Clone, Default)]
pub(super) struct BatteryStatus {
    current: Option<Battery>,
    warned: Warning,
    /// The percentage when the player closed the critical dialog, or in the
    /// last notice since; none until they do.
    dismissed_at: Option<u8>,
    /// Whether the battery was full since the charger was connected.
    charged: bool,
}

impl BatteryStatus {
    pub fn current(&self) -> Option<Battery> {
        self.current
    }

    /// Whether the battery is critical and the player has not answered yet.
    pub fn is_unanswered(&self) -> bool {
        self.dismissed_at.is_none()
            && self.current.is_some_and(|battery| {
                battery.charge == Charge::Discharging && battery.warning == Warning::Critical
            })
    }

    /// The player closed the dialog: notices take over until the charger
    /// is connected.
    pub fn dismiss(&mut self) {
        self.dismissed_at = self.current.map(|battery| battery.percent);
    }

    /// Takes in what UPower reports; none without a battery.
    pub fn update(&mut self, reported: Option<Battery>) -> Option<Change> {
        let before = std::mem::replace(&mut self.current, reported);
        let battery = reported?;
        if battery.charge != Charge::Discharging {
            self.warned = Warning::None;
            self.dismissed_at = None;
            let charged = self.charged;
            self.charged |= battery.charge == Charge::Full;
            let before = before?.charge;
            return match battery.charge {
                Charge::Full if !charged => Some(Change::Tell(NoticeKind::Charged)),
                Charge::Charging if before == Charge::Discharging => {
                    Some(Change::Tell(NoticeKind::Charging(battery.percent)))
                }
                _ => None,
            };
        }
        self.charged = false;
        let warned = self.warned;
        self.warned = warned.max(battery.warning);
        match battery.warning {
            Warning::Critical if self.dismissed_at.is_some_and(|told| battery.percent < told) => {
                self.dismissed_at = Some(battery.percent);
                Some(Change::Warn(NoticeKind::BatteryAlmostEmpty(
                    battery.percent,
                )))
            }
            // A shell that starts with a low battery only shows it in the
            // status bar: the player was told before.
            Warning::Low if warned < Warning::Low && before.is_some() => {
                Some(Change::Warn(NoticeKind::BatteryLow(battery.percent)))
            }
            _ => None,
        }
    }
}

/// The dialog of a critical battery, over whatever shows: at the end of its
/// count, the console sleeps, or powers off when it cannot. During a write,
/// which neither may cut short, it only tells to connect the charger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CriticalDialog {
    pub focus: CriticalButton,
    /// What it leads to; none during a write.
    pub request: Option<PowerRequest>,
    count: Count,
    /// Whether it opened over the power menu; one that opens later is over
    /// it.
    pub(super) over_power_menu: bool,
}

/// The seconds of the dialog, which stand still while logind has a request to
/// answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Count {
    Until { ends_ms: u64 },
    Stopped { seconds: u64 },
}

impl Count {
    fn starting(now_ms: u64) -> Self {
        Self::Until {
            ends_ms: now_ms + CRITICAL_COUNT_MS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CriticalButton {
    Power(PowerRequest),
    /// Closes the dialog; a game paused under it resumes.
    Dismiss,
}

impl CriticalDialog {
    pub(super) fn new(request: Option<PowerRequest>, over_power_menu: bool, now_ms: u64) -> Self {
        Self {
            focus: Self::safe(request),
            request,
            count: Count::starting(now_ms),
            over_power_menu,
        }
    }

    /// The button that loses nothing.
    fn safe(request: Option<PowerRequest>) -> CriticalButton {
        match request {
            Some(PowerRequest::Sleep) => CriticalButton::Power(PowerRequest::Sleep),
            _ => CriticalButton::Dismiss,
        }
    }

    /// The buttons from the left, the safe one first as in every dialog.
    pub fn buttons(&self) -> impl Iterator<Item = CriticalButton> + use<> {
        let (first, second) = match self.request {
            Some(sleep @ PowerRequest::Sleep) => {
                (CriticalButton::Power(sleep), Some(CriticalButton::Dismiss))
            }
            request => (CriticalButton::Dismiss, request.map(CriticalButton::Power)),
        };
        std::iter::once(first).chain(second)
    }

    /// The button that has the focus after a move; none at the edge.
    pub(super) fn focus_after(&self, direction: Direction) -> Option<CriticalButton> {
        let mut buttons = self.buttons();
        match direction {
            Direction::Left => buttons.take_while(|&button| button != self.focus).last(),
            Direction::Right => {
                buttons.find(|&button| button == self.focus)?;
                buttons.next()
            }
            _ => None,
        }
    }

    /// The seconds left, rounded up; none without a count.
    pub(super) fn seconds(&self, now_ms: u64) -> Option<u64> {
        self.request?;
        Some(match self.count {
            Count::Until { ends_ms } => ends_ms.saturating_sub(now_ms).div_ceil(1000),
            Count::Stopped { seconds } => seconds,
        })
    }

    /// When the seconds left change; none while they stand still.
    pub(super) fn next_second_ms(&self, now_ms: u64) -> Option<u64> {
        let left = self.seconds(now_ms)?.saturating_sub(1);
        match self.count {
            Count::Until { ends_ms } => Some(ends_ms - left * 1000),
            Count::Stopped { .. } => None,
        }
    }

    /// What to ask of logind, once the count is over.
    pub(super) fn due(&self, now_ms: u64) -> Option<PowerRequest> {
        self.request
            .filter(|_| matches!(self.count, Count::Until { ends_ms } if now_ms >= ends_ms))
    }

    /// The count stands still while a request `is_pending`, then starts again.
    pub(super) fn follow_request(&mut self, is_pending: bool, now_ms: u64) {
        self.count = match self.count {
            Count::Until { ends_ms } if is_pending => Count::Stopped {
                seconds: ends_ms.saturating_sub(now_ms).div_ceil(1000),
            },
            Count::Stopped { .. } if !is_pending => Count::starting(now_ms),
            count => count,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_battery(percent: u8, warning: Warning) -> Option<Battery> {
        Some(Battery {
            percent,
            charge: Charge::Discharging,
            warning,
        })
    }

    fn plugged_in(percent: u8, charge: Charge) -> Option<Battery> {
        Some(Battery {
            percent,
            charge,
            warning: Warning::None,
        })
    }

    #[test]
    fn each_warning_shows_once_per_discharge_then_each_percent_after_the_dialog() {
        let mut status = BatteryStatus::default();
        for _ in 0..2 {
            assert_eq!(status.update(on_battery(16, Warning::None)), None);
            assert_eq!(
                status.update(on_battery(15, Warning::Low)),
                Some(Change::Warn(NoticeKind::BatteryLow(15)))
            );
            assert_eq!(status.update(on_battery(14, Warning::Low)), None);
            for percent in [5, 4] {
                assert_eq!(status.update(on_battery(percent, Warning::Critical)), None);
                assert!(status.is_unanswered());
            }
            status.dismiss();
            assert!(!status.is_unanswered());
            assert_eq!(status.update(on_battery(4, Warning::Critical)), None);
            let critical = on_battery(3, Warning::Critical);
            assert_eq!(
                status.update(critical),
                Some(Change::Warn(NoticeKind::BatteryAlmostEmpty(3)))
            );
            assert_eq!(status.update(critical), None);
            assert_eq!(status.update(None), None, "UPower goes away");
            assert_eq!(status.update(critical), None);
            assert!(!status.is_unanswered());
            assert_eq!(
                status.update(on_battery(4, Warning::Critical)),
                None,
                "an estimate that goes back up"
            );
            assert_eq!(
                status.update(plugged_in(5, Charge::Charging)),
                Some(Change::Tell(NoticeKind::Charging(5)))
            );
            assert_eq!(status.update(plugged_in(6, Charge::Charging)), None);
        }
        assert_eq!(
            status.update(plugged_in(100, Charge::Full)),
            Some(Change::Tell(NoticeKind::Charged))
        );
        for again in [Charge::Full, Charge::Charging, Charge::Full] {
            assert_eq!(status.update(plugged_in(99, again)), None, "{again:?}");
        }
        assert_eq!(status.update(on_battery(99, Warning::None)), None);
        assert_eq!(
            status.update(plugged_in(100, Charge::Full)),
            Some(Change::Tell(NoticeKind::Charged)),
            "the charger connected again"
        );
    }

    #[test]
    fn the_first_report_asks_only_about_a_critical_battery() {
        for silent in [
            None,
            on_battery(12, Warning::Low),
            plugged_in(50, Charge::Charging),
            plugged_in(100, Charge::Full),
        ] {
            let mut status = BatteryStatus::default();
            assert_eq!(status.update(silent), None, "{silent:?}");
            assert!(!status.is_unanswered(), "{silent:?}");
        }
        let mut status = BatteryStatus::default();
        assert_eq!(status.update(on_battery(4, Warning::Critical)), None);
        assert!(status.is_unanswered());
    }
}
