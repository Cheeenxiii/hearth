//! hearth-machine: asks the drivers what the machine can run, and writes the answer for the
//! shell. It is a process of its own because a driver can crash the one that asks it.

mod compositor;
mod drm;
mod gpu;

use std::path::Path;
use std::process::ExitCode;

use anyhow::Context as _;
use hearth_machine::Machine;
use hearth_system::journal;

use crate::gpu::Gpu;

fn main() -> ExitCode {
    journal::init();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
    Machine::forget().context("cannot remove the last report")?;
    let device = compositor::main_device()?;
    let power = Gpu::of_device(Path::new("/sys"), device).and_then(|gpu| gpu.power());
    let gpu_power = match power {
        Ok(power) => Some(power),
        Err(error) => {
            tracing::info!("the power of the GPU is unknown: {error:#}");
            None
        }
    };
    let machine = Machine { gpu_power };
    tracing::info!(gpu_power, "the machine is known");
    machine.write().context("cannot write the report")
}
