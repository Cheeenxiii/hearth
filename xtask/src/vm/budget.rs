//! What the console takes to start and to run, from the guest journal: systemd logs the
//! highest memory use of a unit as it stops, unless it took under 64 MiB and one second of
//! processor time.
//!
//! The limits stand well above the highest figures of the scenarios that passed before they
//! were set, so that they stop a clear regression and not the variation from one run to the
//! next. They are those of a VM: a real machine has its own (ADR 0005).

use std::fmt;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use super::journal::Entry;
use super::scenario::{
    COMPOSITOR_UNIT, GAME_UNIT_PREFIX, SHELL_UNIT, Scenario, UNIT_STARTED_MESSAGE_ID, UnitEvents,
};

/// `MESSAGE_ID` of the entry the service manager logs about what a stopped unit used.
const UNIT_RESOURCES_MESSAGE_ID: &str = "ae8f7b866b0347b9af31fe1c80b127c0";

/// The highest memory use a scenario allows, in MiB.
struct Memory {
    compositor: u64,
    shell: u64,
    game: u64,
}

impl Memory {
    fn of(scenario: Scenario) -> Self {
        let one_screen = Self {
            compositor: 384,
            shell: 576,
            // The game for the Game Boy Advance.
            game: 128,
        };
        match scenario {
            Scenario::TwoScreens => Self {
                compositor: 432,
                shell: 768,
                game: 320,
            },
            // Each unplug shows the dialog about the controller over the game: a second window,
            // which the processor draws here and which stays ready for the next time.
            Scenario::InputPlumberKilled => Self {
                shell: 640,
                ..one_screen
            },
            Scenario::TwoDiscs => Self {
                game: 320,
                ..one_screen
            },
            // Its game draws in 3D without a GPU, on more processors, each with memory of its own.
            Scenario::MachineFit => Self {
                shell: 704,
                game: 320,
                ..one_screen
            },
            // Both start the Windows test game, and Proton copies files to prepare the first
            // start. The kernel keeps more of them in memory in the one that has no shell.
            Scenario::Games => Self {
                game: 1344,
                ..one_screen
            },
            // On an output of four times the pixels.
            Scenario::WindowsGame => Self {
                compositor: 512,
                shell: 1024,
                game: 960,
            },
            _ => one_screen,
        }
    }
}

/// From the start of the kernel to the shell's first screen. Startup varies more than memory
/// with the load of the host, and the slowest case has two displays drawn by the processor.
const FIRST_SCREEN: Duration = Duration::from_secs(40);

/// What the guest used. Memory is the highest of the unit over all boots, in bytes, with the
/// files it has the kernel keep. A program that restarted may have no report: systemd
/// makes none for the run that ended in the restart, and the last one may be too small.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Usage {
    /// From the start of the kernel to the shell's first screen, in the last boot.
    pub first_screen_ms: Option<u64>,
    pub compositor_bytes: Option<u64>,
    pub shell_bytes: Option<u64>,
    pub game_bytes: Option<u64>,
}

impl Usage {
    /// What is left of it when the guest boots again.
    pub fn after_restart(self) -> Self {
        Self {
            first_screen_ms: None,
            ..self
        }
    }

    /// Takes note of `entry` if the user manager reports one of these figures in it.
    pub fn record(&mut self, entry: &Entry) {
        let Some(unit) = entry.text("USER_UNIT") else {
            return;
        };
        let number = |field| entry.text(field)?.parse::<u64>().ok();
        match entry.text("MESSAGE_ID") {
            Some(UNIT_STARTED_MESSAGE_ID)
                if unit == SHELL_UNIT && entry.text("JOB_RESULT") == Some("done") =>
            {
                self.first_screen_ms = self
                    .first_screen_ms
                    .or_else(|| Some(number("__MONOTONIC_TIMESTAMP")? / 1000));
            }
            Some(UNIT_RESOURCES_MESSAGE_ID) => {
                let highest = match unit {
                    COMPOSITOR_UNIT => &mut self.compositor_bytes,
                    SHELL_UNIT => &mut self.shell_bytes,
                    unit if unit.starts_with(GAME_UNIT_PREFIX) => &mut self.game_bytes,
                    _ => return,
                };
                *highest = (*highest).max(number("MEMORY_PEAK"));
            }
            _ => {}
        }
    }

    /// Fails if a figure is over its limit, or is missing though its program ran and never
    /// restarted, in any boot. Without hardware virtualisation (`timed` is false) the time to start
    /// says nothing.
    pub fn check(
        &self,
        scenario: Scenario,
        compositor: &UnitEvents,
        shell: &UnitEvents,
        game_ran: bool,
        timed: bool,
    ) -> Result<()> {
        let memory = Memory::of(scenario);
        let must_report = |unit: &UnitEvents| unit.starts > 0 && unit.restarts == 0;
        for (name, used, limit, required) in [
            (
                "compositor",
                self.compositor_bytes,
                memory.compositor,
                must_report(compositor),
            ),
            ("shell", self.shell_bytes, memory.shell, must_report(shell)),
            (
                "game",
                self.game_bytes,
                memory.game,
                game_ran && !scenario.plays_small_program(),
            ),
        ] {
            let Some(used) = used else {
                ensure!(!required, "the memory of the {name} was not reported");
                continue;
            };
            let used = used.div_ceil(1 << 20);
            ensure!(
                used <= limit,
                "the {name} took {used} MiB of memory, over its limit of {limit}"
            );
        }
        if shell.starts > 0 && timed {
            let taken = self
                .first_screen_ms
                .map(Duration::from_millis)
                .context("the time of the first screen was not reported")?;
            ensure!(
                taken <= FIRST_SCREEN,
                "the first screen took {} ms, over its limit of {}",
                taken.as_millis(),
                FIRST_SCREEN.as_millis()
            );
        }
        Ok(())
    }
}

impl fmt::Display for Usage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mib = |bytes: Option<u64>| {
            bytes.map_or_else(
                || "none".to_owned(),
                |bytes| format!("{} MiB", bytes.div_ceil(1 << 20)),
            )
        };
        let first_screen = self
            .first_screen_ms
            .map_or_else(|| "none".to_owned(), |ms| format!("{ms} ms"));
        write!(
            f,
            "first screen: {first_screen}; highest memory: compositor {}, shell {}, game {}",
            mib(self.compositor_bytes),
            mib(self.shell_bytes),
            mib(self.game_bytes)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::journal::entry;

    fn resources(unit: &str, mib: u64) -> Entry {
        entry(&[
            ("MESSAGE_ID", UNIT_RESOURCES_MESSAGE_ID),
            ("USER_UNIT", unit),
            ("MEMORY_PEAK", &(mib << 20).to_string()),
        ])
    }

    fn shell_started(seconds: u64) -> Entry {
        entry(&[
            ("MESSAGE_ID", UNIT_STARTED_MESSAGE_ID),
            ("USER_UNIT", SHELL_UNIT),
            ("JOB_RESULT", "done"),
            ("__MONOTONIC_TIMESTAMP", &(seconds * 1_000_000).to_string()),
        ])
    }

    fn events(starts: u32, restarts: u32) -> UnitEvents {
        UnitEvents {
            starts,
            restarts,
            ..UnitEvents::default()
        }
    }

    fn usage(entries: &[Entry]) -> Usage {
        let mut usage = Usage::default();
        for entry in entries {
            usage.record(entry);
        }
        usage
    }

    fn error(usage: &Usage) -> String {
        usage
            .check(Scenario::Play, &events(1, 0), &events(1, 0), true, true)
            .err()
            .map_or_else(String::new, |err| format!("{err:#}"))
    }

    #[test]
    fn a_restart_keeps_the_highest_memory_and_forgets_the_first_screen() {
        let mut usage = usage(&[shell_started(10), resources(SHELL_UNIT, 300)]).after_restart();
        usage.record(&resources(SHELL_UNIT, 200));
        assert_eq!(usage.shell_bytes, Some(300 << 20));
        assert_eq!(usage.first_screen_ms, None);
    }

    #[test]
    fn a_unit_that_starts_again_counts_for_its_first_start_and_highest_use() {
        let usage = usage(&[
            shell_started(11),
            resources(SHELL_UNIT, 300),
            shell_started(40),
            resources(SHELL_UNIT, 130),
            resources(COMPOSITOR_UNIT, 230),
            resources("hearth-game-1234.service", 75),
            resources("hearth-games.slice", 999),
        ]);
        assert_eq!(
            usage,
            Usage {
                first_screen_ms: Some(11_000),
                compositor_bytes: Some(230 << 20),
                shell_bytes: Some(300 << 20),
                game_bytes: Some(75 << 20),
            }
        );
        assert_eq!(error(&usage), "");
    }

    #[test]
    fn a_figure_over_its_limit_fails() {
        let memory = Memory::of(Scenario::Play);
        let within = [
            shell_started(11),
            resources(SHELL_UNIT, memory.shell),
            resources(COMPOSITOR_UNIT, memory.compositor),
            resources("hearth-game-1234.service", memory.game),
        ];
        assert_eq!(error(&usage(&within)), "");
        for (index, over, name) in [
            (0, shell_started(41), "first screen"),
            (1, resources(SHELL_UNIT, memory.shell + 1), "shell"),
            (
                2,
                resources(COMPOSITOR_UNIT, memory.compositor + 1),
                "compositor",
            ),
            (
                3,
                resources("hearth-game-1234.service", memory.game + 1),
                "game",
            ),
        ] {
            let mut entries = within.clone();
            entries[index] = over;
            let error = error(&usage(&entries));
            assert!(
                error.contains(name) && error.contains("over its limit"),
                "{error}"
            );
        }
    }

    #[test]
    fn a_restarted_program_may_lack_its_last_report() {
        let usage = usage(&[shell_started(11), resources(SHELL_UNIT, 300)]);
        let (once, restarted) = (events(1, 0), events(2, 1));
        assert!(
            usage
                .check(Scenario::Hang, &restarted, &once, false, true)
                .is_ok()
        );
        assert!(
            usage
                .check(Scenario::Hang, &once, &once, false, true)
                .is_err()
        );
        let over = Usage {
            compositor_bytes: Some(1 << 30),
            ..usage
        };
        assert!(
            over.check(Scenario::Hang, &restarted, &once, false, true)
                .is_err()
        );
    }

    #[test]
    fn a_missing_figure_fails_only_for_a_program_that_ran() {
        let usage = usage(&[resources(COMPOSITOR_UNIT, 230)]);
        let (never, once) = (events(0, 0), events(1, 0));
        assert!(
            usage
                .check(Scenario::Games, &once, &never, false, true)
                .is_ok()
        );
        assert!(error(&usage).contains("shell was not reported"));
        let without_game = Usage {
            shell_bytes: Some(1),
            first_screen_ms: Some(1),
            ..usage
        };
        let check = |scenario| without_game.check(scenario, &once, &once, true, true);
        assert!(check(Scenario::Play).is_err());
        assert!(check(Scenario::NativeGame).is_ok());
        let slow = Usage {
            first_screen_ms: Some(300_000),
            shell_bytes: Some(1),
            ..usage
        };
        assert!(
            slow.check(Scenario::Boot, &once, &once, false, false)
                .is_ok()
        );
        assert!(
            slow.check(Scenario::Boot, &once, &once, false, true)
                .is_err()
        );
    }
}
