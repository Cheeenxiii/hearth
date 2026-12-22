//! The console's battery, and the notices it calls for
//! (`docs/design/feedback.md`, "Battery").

use super::notices::NoticeKind;

/// The battery, as UPower reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Battery {
    pub percent: u8,
    pub charge: Charge,
    pub warning: Warning,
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
    /// The percentage in the last critical notice.
    critical_percent: Option<u8>,
    /// Whether the battery was full since the charger was connected.
    charged: bool,
}

impl BatteryStatus {
    pub fn current(&self) -> Option<Battery> {
        self.current
    }

    /// Takes in what UPower reports; none without a battery.
    pub fn update(&mut self, reported: Option<Battery>) -> Option<Change> {
        let before = std::mem::replace(&mut self.current, reported);
        let Some(battery) = reported else {
            *self = Self::default();
            return None;
        };
        if battery.charge != Charge::Discharging {
            self.warned = Warning::None;
            self.critical_percent = None;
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
            Warning::Critical
                if self
                    .critical_percent
                    .is_none_or(|told| battery.percent < told) =>
            {
                self.critical_percent = Some(battery.percent);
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
    fn each_warning_shows_once_per_discharge_then_each_percent_of_the_last() {
        let mut status = BatteryStatus::default();
        for _ in 0..2 {
            assert_eq!(status.update(on_battery(16, Warning::None)), None);
            assert_eq!(
                status.update(on_battery(15, Warning::Low)),
                Some(Change::Warn(NoticeKind::BatteryLow(15)))
            );
            assert_eq!(status.update(on_battery(14, Warning::Low)), None);
            for percent in [5, 4] {
                let critical = on_battery(percent, Warning::Critical);
                assert_eq!(
                    status.update(critical),
                    Some(Change::Warn(NoticeKind::BatteryAlmostEmpty(percent)))
                );
                assert_eq!(status.update(critical), None);
            }
            assert_eq!(
                status.update(on_battery(5, Warning::Critical)),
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
    fn the_first_report_tells_only_of_an_almost_empty_battery() {
        for silent in [
            None,
            on_battery(12, Warning::Low),
            plugged_in(50, Charge::Charging),
            plugged_in(100, Charge::Full),
        ] {
            assert_eq!(BatteryStatus::default().update(silent), None, "{silent:?}");
        }
        assert_eq!(
            BatteryStatus::default().update(on_battery(4, Warning::Critical)),
            Some(Change::Warn(NoticeKind::BatteryAlmostEmpty(4)))
        );
    }
}
