//! How busy the programs of the game keep the GPU, from the counters that the kernel's drivers
//! give for each client (<https://docs.kernel.org/gpu/drm-usage-stats.html>).

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::time::Duration;

/// Where the files of GPUs are.
const DEVICES: &str = "/dev/dri/";

/// What the clients of the game had used at one time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Usage(HashMap<Client, BTreeMap<String, Engine>>);

/// What a game had the GPU do for some time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Work {
    /// The game does not use it.
    None,
    /// The driver counts nothing.
    Uncounted,
    /// The part of the time in which the engine of the GPU that worked most did so.
    Busy(f64),
}

/// A client of a driver, which several files of several processes may be.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
struct Client {
    device: String,
    id: String,
}

/// What a client had used of one kind of engine of the GPU.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Engine {
    /// In nanoseconds.
    time: Option<u64>,
    /// In cycles, with those that the engine had gone through.
    cycles: Option<u64>,
    total_cycles: Option<u64>,
    /// How many engines of this kind there are, when there are several.
    capacity: Option<u32>,
}

impl Usage {
    /// Reads the counters of every process that `proc` shows.
    pub fn read(proc: &Path) -> Usage {
        let mut usage = Usage::default();
        let processes = fs::read_dir(proc).into_iter().flatten().flatten();
        for process in processes {
            let is_process = |name: &str| name.bytes().all(|byte| byte.is_ascii_digit());
            if !process.file_name().to_str().is_some_and(is_process) {
                continue;
            }
            // A process may end, or close a file, at any time.
            let files = fs::read_dir(process.path().join("fd"));
            for file in files.into_iter().flatten().flatten() {
                let is_device = fs::read_link(file.path()).is_ok_and(|target| {
                    target
                        .as_os_str()
                        .as_encoded_bytes()
                        .starts_with(DEVICES.as_bytes())
                });
                let told = process.path().join("fdinfo").join(file.file_name());
                if is_device && let Ok(told) = fs::read_to_string(told) {
                    usage.add(&told);
                }
            }
        }
        usage
    }

    #[cfg(test)]
    pub fn of(told: &str) -> Usage {
        let mut usage = Usage::default();
        usage.add(told);
        usage
    }

    /// Adds what one file tells of its client.
    fn add(&mut self, told: &str) {
        let mut client = Client::default();
        let mut engines: BTreeMap<String, Engine> = BTreeMap::new();
        for (key, value) in told.lines().filter_map(|line| line.split_once(':')) {
            let value = value.trim();
            let number = || value.split_whitespace().next()?.parse().ok();
            if key == "drm-driver" && value == "amdgpu" {
                // It leaves out the engines that have done nothing.
                engines.entry("gfx".to_owned()).or_default().time = Some(0);
            } else if key == "drm-pdev" {
                client.device = value.to_owned();
            } else if key == "drm-client-id" {
                client.id = value.to_owned();
            } else if let Some(name) = key.strip_prefix("drm-engine-capacity-") {
                engines.entry(name.to_owned()).or_default().capacity =
                    number().and_then(|count| u32::try_from(count).ok());
            } else if let Some(name) = key.strip_prefix("drm-engine-") {
                engines.entry(name.to_owned()).or_default().time = number();
            } else if let Some(name) = key.strip_prefix("drm-total-cycles-") {
                engines.entry(name.to_owned()).or_default().total_cycles = number();
            } else if let Some(name) = key.strip_prefix("drm-cycles-") {
                engines.entry(name.to_owned()).or_default().cycles = number();
            }
        }
        if !client.id.is_empty() {
            self.0.insert(client, engines);
        }
    }

    /// What the game had the GPU do in the time `elapsed` since `before`, if it can be told yet.
    pub fn work_since(&self, before: &Usage, elapsed: Duration) -> Option<Work> {
        let counted = |engine: &Engine| engine.time.is_some() || engine.cycles.is_some();
        if self.0.is_empty() {
            return Some(Work::None);
        }
        if !self.0.values().flat_map(BTreeMap::values).any(counted) {
            return Some(Work::Uncounted);
        }
        let mut busy: HashMap<(&str, &str), f64> = HashMap::new();
        for (client, engines) in &self.0 {
            for (name, engine) in engines {
                let earlier = before.0.get(client).and_then(|engines| engines.get(name));
                if let Some(part) = engine.busy_since(earlier.copied(), elapsed) {
                    *busy.entry((&client.device, name)).or_default() += part;
                }
            }
        }
        busy.into_values().reduce(f64::max).map(Work::Busy)
    }
}

impl Engine {
    /// The same for one client, which is new if there is no `earlier`.
    fn busy_since(self, earlier: Option<Engine>, elapsed: Duration) -> Option<f64> {
        let since = |now: Option<u64>, then: fn(Engine) -> Option<u64>| {
            Some(now?.saturating_sub(earlier.and_then(then).unwrap_or(0)) as f64)
        };
        let part = if self.time.is_some() {
            since(self.time, |engine| engine.time)? / elapsed.as_nanos().max(1) as f64
        } else {
            // The total runs from before the client: a new one tells nothing yet.
            earlier?;
            let total = since(self.total_cycles, |engine| engine.total_cycles)?;
            since(self.cycles, |engine| engine.cycles)? / total.max(1.0)
        };
        Some(part / f64::from(self.capacity.unwrap_or(1).max(1)))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn usage(files: &[&str]) -> Usage {
        let mut usage = Usage::default();
        for file in files {
            usage.add(file);
        }
        usage
    }

    /// As `amdgpu` writes it, for the client `id`.
    fn amdgpu(id: u32, graphics: u64, compute: u64) -> String {
        format!(
            "pos:\t0\nflags:\t02100002\ndrm-driver:\tamdgpu\ndrm-client-id:\t{id}\n\
             drm-pdev:\t0000:04:00.0\ndrm-memory-vram:\t1024 KiB\n\
             drm-engine-gfx:\t{graphics} ns\ndrm-engine-compute:\t{compute} ns\n"
        )
    }

    #[test]
    fn the_busiest_engine_counts_with_every_client_of_the_game() {
        let before = usage(&[&amdgpu(1, 5_000_000_000, 0), &amdgpu(2, 0, 100_000_000)]);
        let after = usage(&[
            &amdgpu(1, 5_500_000_000, 0),
            &amdgpu(2, 200_000_000, 400_000_000),
            // A program that started meanwhile.
            &amdgpu(3, 100_000_000, 0),
        ]);
        let work = after.work_since(&before, SECOND);
        assert!(
            matches!(work, Some(Work::Busy(busy)) if (busy - 0.8).abs() < 1e-6),
            "{work:?}"
        );
    }

    #[test]
    fn a_client_open_in_several_files_counts_once() {
        let before = usage(&[&amdgpu(1, 0, 0), &amdgpu(1, 0, 0)]);
        let after = usage(&[&amdgpu(1, 500_000_000, 0), &amdgpu(1, 500_000_000, 0)]);
        assert_eq!(after.work_since(&before, SECOND), Some(Work::Busy(0.5)));
    }

    /// As `xe` writes it, and `i915` for its two video engines.
    #[test]
    fn cycles_and_several_engines_of_a_kind_are_understood() {
        let xe = |cycles: u64, total: u64| {
            format!(
                "drm-driver:\txe\ndrm-client-id:\t7\ndrm-pdev:\t0000:00:02.0\n\
                 drm-cycles-rcs:\t{cycles}\ndrm-total-cycles-rcs:\t{total}\n"
            )
        };
        let (before, after) = (usage(&[&xe(100, 1000)]), usage(&[&xe(400, 2000)]));
        assert_eq!(after.work_since(&before, SECOND), Some(Work::Busy(0.3)));
        assert_eq!(after.work_since(&Usage::default(), SECOND), None);

        let i915 = |time: u64| {
            format!(
                "drm-driver:\ti915\ndrm-client-id:\t7\ndrm-pdev:\t0000:00:02.0\n\
                 drm-engine-video:\t{time} ns\ndrm-engine-capacity-video:\t2\n"
            )
        };
        let (before, after) = (usage(&[&i915(0)]), usage(&[&i915(1_000_000_000)]));
        assert_eq!(after.work_since(&before, SECOND), Some(Work::Busy(0.5)));
    }

    #[test]
    fn a_driver_that_counts_nothing_is_told_from_a_game_without_the_gpu() {
        let nouveau = "drm-driver:\tnouveau\ndrm-client-id:\t1\ndrm-pdev:\t0000:01:00.0\n";
        let work = usage(&[nouveau]).work_since(&usage(&[nouveau]), SECOND);
        assert_eq!(work, Some(Work::Uncounted));
        let idle = "drm-driver:\tamdgpu\ndrm-client-id:\t1\ndrm-pdev:\t0000:04:00.0\n";
        let work = usage(&[idle]).work_since(&usage(&[idle]), SECOND);
        assert_eq!(work, Some(Work::Busy(0.0)));
        let work = Usage::default().work_since(&Usage::default(), SECOND);
        assert_eq!(work, Some(Work::None));
    }

    #[test]
    fn only_the_files_of_gpus_are_read() -> anyhow::Result<()> {
        let proc = tempfile::tempdir()?;
        for (process, file, target) in [
            ("12", "3", "/dev/dri/renderD128"),
            ("12", "4", "/home/game"),
            ("self", "3", "/dev/dri/renderD128"),
        ] {
            let process = proc.path().join(process);
            fs::create_dir_all(process.join("fd"))?;
            fs::create_dir_all(process.join("fdinfo"))?;
            symlink(target, process.join("fd").join(file))?;
            let id = if target == "/home/game" { 2 } else { 1 };
            fs::write(process.join("fdinfo").join(file), amdgpu(id, 1, 0))?;
        }
        fs::create_dir(proc.path().join("13"))?;
        assert_eq!(Usage::read(proc.path()), usage(&[&amdgpu(1, 1, 0)]));
        Ok(())
    }
}
