//! hearth-machine: asks the drivers what the machine can run, and writes the answer for the
//! shell. It is a process of its own because a driver can crash the one that asks it.

mod compositor;
mod drm;
mod gpu;
mod opengl_es;
mod processor;
mod vulkan;

use std::path::Path;
use std::process::ExitCode;

use anyhow::Context as _;
use hearth_machine_report::Machine;
use hearth_system::journal;
use wayland_client::Connection;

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
    let mut machine = Machine {
        processor: known(
            "the processor",
            processor::extensions(Path::new("/proc/cpuinfo")),
        ),
        ..Machine::default()
    };
    machine.write().context("cannot write the report")?;
    let connection = Connection::connect_to_env().context("cannot reach the compositor")?;
    let device = compositor::main_device(&connection)?;
    let power = Gpu::of_device(Path::new("/sys"), device).and_then(|gpu| gpu.power());
    machine.gpu_power = known("the power of the GPU", power);
    // What the kernel says is kept if the driver, loaded from here on, crashes.
    machine.write().context("cannot write the report")?;
    let driver = known("OpenGL ES", opengl_es::Driver::of(&connection));
    machine.opengl_es = driver.as_ref().map(|driver| driver.latest);
    machine.write().context("cannot write the report")?;
    machine.vulkan = known("Vulkan", vulkan::is_offered());
    machine.write().context("cannot write the report")?;
    machine.gpu = driver.and_then(|driver| known("the name of the GPU", driver.name()));
    machine.write().context("cannot write the report")?;
    tracing::info!(
        gpu_power = machine.gpu_power,
        gpu = machine.gpu,
        opengl_es = machine.opengl_es.map(tracing::field::display),
        vulkan = machine.vulkan,
        "the machine is known"
    );
    Ok(())
}

fn known<T>(what: &str, read: anyhow::Result<T>) -> Option<T> {
    read.inspect_err(|error| tracing::info!("{what} is unknown: {error:#}"))
        .ok()
}
