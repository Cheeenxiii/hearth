//! The machine that a scenario runs on, which tells whether a slow scenario is Hearth's doing:
//! the runners of CI are not all the same.

use std::fmt;
use std::fs;

use anyhow::{Context, Result};
use serde::Serialize;

/// The model of the host's processor, which the kernel does not name on every architecture.
pub fn processor() -> Result<Option<String>> {
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").context("reading /proc/cpuinfo")?;
    Ok(model(&cpuinfo).map(str::to_owned))
}

fn model(cpuinfo: &str) -> Option<&str> {
    cpuinfo
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.trim() == "model name")
        .map(|(_, model)| model.trim())
}

/// The time of the host's processors since it started, in clock ticks.
#[derive(Debug, Clone, Copy)]
pub struct Time {
    total: u64,
    idle: u64,
    stolen: u64,
}

impl Time {
    pub fn now() -> Result<Self> {
        let stat = fs::read_to_string("/proc/stat").context("reading /proc/stat")?;
        Self::parse(&stat).context("/proc/stat does not tell the time of the processors")
    }

    fn parse(stat: &str) -> Option<Self> {
        let fields: Vec<u64> = stat
            .lines()
            .next()?
            .strip_prefix("cpu ")?
            .split_whitespace()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        // Times of guests, which follow, are also in those of the programs.
        let &[_user, _nice, _system, idle, waiting, _irq, _softirq, stolen] =
            fields.first_chunk::<8>()?;
        Some(Self {
            total: fields[..8].iter().sum(),
            idle: idle + waiting,
            stolen,
        })
    }

    /// How the time since `start` was spent.
    pub fn since(self, start: Self) -> Load {
        let total = self.total.saturating_sub(start.total).max(1);
        let percent = |now: u64, then: u64| now.saturating_sub(then) * 100 / total;
        Load {
            idle_percent: percent(self.idle, start.idle),
            stolen_percent: percent(self.stolen, start.stolen),
        }
    }
}

/// How the host's processors spent the time of a scenario.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Load {
    pub idle_percent: u64,
    /// What other machines on the same hardware took.
    pub stolen_percent: u64,
}

impl fmt::Display for Load {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "host processors: {}% idle, {}% taken by other machines",
            self.idle_percent, self.stolen_percent
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_processor_is_named_where_the_kernel_names_it() {
        let x86 = "processor\t: 0\nmodel\t\t: 25\nmodel name\t: AMD EPYC 7763\n\nprocessor\t: 1\n";
        assert_eq!(model(x86), Some("AMD EPYC 7763"));
        assert_eq!(model("processor\t: 0\nCPU part\t: 0xd49\n"), None);
    }

    #[test]
    fn the_load_is_that_of_the_scenario_alone() {
        let start = Time::parse("cpu  100 0 100 800 0 0 0 0 50 0\ncpu0 1 0 1 8\n");
        let end = Time::parse("cpu  400 0 300 1000 100 0 0 200 90 0\n");
        assert_eq!(
            start.zip(end).map(|(start, end)| end.since(start)),
            Some(Load {
                idle_percent: 30,
                stolen_percent: 20,
            })
        );
        assert!(Time::parse("intr 1 2 3\n").is_none());
    }
}
