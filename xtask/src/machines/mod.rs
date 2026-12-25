//! The machines with a 64-bit ARM processor that the image has the drivers for, found in the
//! device trees that Linux publishes (ADR 0059).
//!
//! From the kernel's package, it follows what the storage, the USB ports, the display and the
//! GPU of each machine depend on, and looks for a driver of each. It writes the modules that
//! start all these machines, which go in the initrd, and a report of what is covered and what
//! lacks. That a driver exists does not prove that it works.

mod kernel;
mod tree;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

use self::kernel::{Driver, Kernel};
use self::tree::Tree;

/// What the image is configured with, and what is read.
const MODULES: &str = "image/mkosi.conf.d/arm64/mkosi.conf.d/machines.conf";
const REPORT: &str = "docs/arm-machines.md";

/// GPUs without OpenGL ES 3, which Hearth draws with.
const OLD_GPUS: [&str; 5] = [
    "arm,mali-300",
    "arm,mali-400",
    "arm,mali-450",
    "brcm,bcm2835-v3d",
    "vivante,gc",
];

#[derive(clap::Args)]
pub struct Args {
    /// The directory where the packages of the kernel and of its firmware are unpacked.
    #[arg(long)]
    packages: PathBuf,
    /// Only check that the written files are those of this kernel.
    #[arg(long)]
    check: bool,
}

pub fn run(args: &Args) -> Result<()> {
    let machines = Machines::read(&args.packages)?;
    let root = crate::repo_root();
    let mut stale = Vec::new();
    for (file, content) in [(MODULES, modules(&machines)), (REPORT, report(&machines))] {
        let path = root.join(file);
        if args.check {
            let written = path.exists().then(|| fs::read_to_string(&path)).transpose();
            if written.with_context(|| format!("cannot read {file}"))? != Some(content) {
                stale.push(file);
            }
        } else {
            let dir = path.parent().context("no directory")?;
            fs::create_dir_all(dir)?;
            fs::write(&path, content).with_context(|| format!("cannot write {file}"))?;
        }
    }
    if !stale.is_empty() {
        bail!(
            "{} are not those of this kernel: run `cargo xtask machines --packages {}`",
            stale.join(" and "),
            args.packages.display()
        );
    }
    Ok(())
}

/// The machines of a kernel's device trees.
struct Machines {
    /// Those that have every part a console starts with.
    complete: Vec<Machine>,
    /// How many of the others there are for each reason.
    left_out: BTreeMap<LeftOut, u32>,
}

impl Machines {
    fn read(packages: &Path) -> Result<Self> {
        let kernel = Kernel::read(packages)?;
        let trees = packages.join("boot/dtbs");
        let mut machines = Self {
            complete: Vec::new(),
            left_out: BTreeMap::new(),
        };
        for path in device_trees(&trees)? {
            let blob =
                fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
            let tree = Tree::parse(&blob).with_context(|| path.display().to_string())?;
            match Machine::read(&tree, &kernel) {
                Ok(machine) => machines.complete.push(machine),
                Err(reason) => *machines.left_out.entry(reason).or_default() += 1,
            }
        }
        ensure!(
            !machines.complete.is_empty(),
            "no machine in {}",
            trees.display()
        );
        Ok(machines)
    }

    fn covered(&self) -> impl Iterator<Item = &Machine> {
        let complete = self.complete.iter();
        complete.filter(|machine| machine.missing.is_empty())
    }
}

/// The device trees in `dir`, but for the `-el2` ones, for systems that replace the
/// machine's hypervisor: no firmware gives them.
fn device_trees(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut dirs = vec![dir.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir).with_context(|| format!("cannot list {}", dir.display()))? {
            let path = entry?.path();
            if path.is_dir() {
                dirs.push(path);
            } else if device_tree_name(&path).is_some_and(|name| !name.ends_with("-el2")) {
                found.push(path);
            }
        }
    }
    found.sort_unstable();
    Ok(found)
}

/// The name of a device tree, if `path` is one.
fn device_tree_name(path: &Path) -> Option<&str> {
    path.file_name()?.to_str()?.strip_suffix(".dtb")
}

/// Why a machine is not looked into, in the order of the report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LeftOut {
    Storage,
    Usb,
    Screen,
    Gpu,
    OldGpu,
}

impl LeftOut {
    fn as_str(self) -> &'static str {
        match self {
            Self::Storage => "Without storage",
            Self::Usb => "Without a USB port",
            Self::Screen => "Without a screen or an output for one",
            Self::Gpu => "Without a GPU",
            Self::OldGpu => "With a GPU that stops before OpenGL ES 3",
        }
    }
}

/// What a device is to a console, by the names that the specification of device trees
/// recommends and those that makers use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Storage,
    /// A bus where storage may be, which a device tree does not tell.
    StorageBus,
    Usb,
    /// It shows a picture: a panel, or an output for a screen.
    Screen,
    /// It takes part in the picture that a screen shows.
    Display,
    Gpu,
}

impl Role {
    fn of(tree: &Tree, node: usize) -> Option<Self> {
        let compatible = tree.compatible(node);
        if compatible
            .iter()
            .any(|&id| matches!(id, "dp-connector" | "hdmi-connector"))
        {
            return tree.is_linked(node).then_some(Self::Screen);
        }
        match tree.name(node) {
            "gpu" => Some(Self::Gpu),
            "mmc" | "sdhci" | "ufs" | "ufshc" => Some(Self::Storage),
            "pci" | "pcie" => Some(Self::StorageBus),
            "usb" => Some(Self::Usb),
            "displayport-controller" | "dp" | "edp" | "hdmi" | "hdmi-tx" | "panel" => {
                Some(Self::Screen)
            }
            "display-controller" | "display-engine" | "display-subsystem" | "dsi" | "hvs"
            | "lcd-controller" | "vop" | "vpu" => Some(Self::Display),
            _ => compatible
                .iter()
                .any(|id| id.contains("v3d"))
                .then_some(Self::Gpu),
        }
    }
}

/// What starts a device: the modules of all it depends on, and what lacks.
#[derive(Debug, Clone, Default)]
struct Needs {
    modules: BTreeSet<String>,
    /// The devices without a driver, and the files of firmware that a GPU lacks.
    missing: BTreeSet<String>,
}

impl Needs {
    fn of(tree: &Tree, kernel: &Kernel, node: usize, role: Role) -> Self {
        let mut needs = Self::default();
        if role == Role::Gpu {
            let firmware = tree.firmware(node).into_iter();
            let lacking = firmware.filter(|name| !kernel.has_firmware(name));
            needs.missing.extend(lacking.map(str::to_owned));
        }
        let linked = matches!(role, Role::Screen | Role::Display);
        let mut seen = BTreeSet::new();
        let mut next = vec![node];
        while let Some(node) = next.pop() {
            if !seen.insert(node) {
                continue;
            }
            let compatible = tree.compatible(node);
            match kernel.driver(&compatible) {
                Some(Driver::BuiltIn) => {}
                Some(Driver::Module(module)) => {
                    needs.modules.insert(module.to_owned());
                    needs
                        .modules
                        .extend(kernel.created_by(module).iter().cloned());
                }
                None => {
                    needs.missing.insert(compatible[0].to_owned());
                }
            }
            next.extend(tree.needs(node, linked));
        }
        needs
    }

    fn add(&mut self, other: Self) {
        self.modules.extend(other.modules);
        self.missing.extend(other.missing);
    }

    /// Adds those of `devices` that lack nothing, or else the one that lacks the least: one
    /// that works is enough.
    fn add_any(&mut self, devices: Vec<Self>) {
        let (working, others): (Vec<_>, Vec<_>) = devices
            .into_iter()
            .partition(|device| device.missing.is_empty());
        if working.is_empty() {
            let closest = others.into_iter().min_by_key(|device| device.missing.len());
            self.add(closest.unwrap_or_default());
        } else {
            working.into_iter().for_each(|device| self.add(device));
        }
    }
}

/// A machine that has every part, with a GPU that Hearth can draw with.
struct Machine {
    model: String,
    /// The identifier of its processor.
    processor: String,
    modules: BTreeSet<String>,
    missing: BTreeSet<String>,
}

impl Machine {
    fn read(tree: &Tree, kernel: &Kernel) -> Result<Self, LeftOut> {
        let devices: Vec<_> = tree
            .devices()
            .filter_map(|node| Some((node, Role::of(tree, node)?)))
            .collect();
        let has = |role| devices.iter().any(|&(_, of)| of == role);
        let storage = if has(Role::Storage) {
            Role::Storage
        } else {
            Role::StorageBus
        };
        for (role, reason) in [
            (storage, LeftOut::Storage),
            (Role::Usb, LeftOut::Usb),
            (Role::Screen, LeftOut::Screen),
            (Role::Gpu, LeftOut::Gpu),
        ] {
            if !has(role) {
                return Err(reason);
            }
        }

        let of_role = |role| {
            let devices = devices.iter().filter(move |&&(_, of)| of == role);
            devices.map(move |&(node, role)| (node, Needs::of(tree, kernel, node, role)))
        };
        let mut needs = Needs {
            modules: kernel.created_built_in().clone(),
            ..Needs::default()
        };
        for role in [storage, Role::Usb] {
            needs.add_any(of_role(role).map(|(_, needs)| needs).collect());
        }
        for (_, display) in of_role(Role::Screen).chain(of_role(Role::Display)) {
            needs.add(display);
        }
        for (node, gpu) in of_role(Role::Gpu) {
            let old = |id: &&str| OLD_GPUS.iter().any(|gpu| id.starts_with(gpu));
            if tree.compatible(node).iter().any(old) {
                return Err(LeftOut::OldGpu);
            }
            needs.add(gpu);
        }
        let processor = tree.compatible(0).last().copied().unwrap_or_default();
        Ok(Self {
            model: tree.model(),
            processor: processor.to_owned(),
            modules: needs.modules,
            missing: needs.missing,
        })
    }
}

/// The configuration that puts in the initrd the modules of the machines covered.
fn modules(machines: &Machines) -> String {
    let modules: BTreeSet<_> = machines
        .covered()
        .flat_map(|machine| &machine.modules)
        .collect();
    let mut file = "\
# Written by `cargo xtask machines`: the modules with which every machine of
# docs/arm-machines.md reaches its first screen.

[Content]
KernelInitrdModules=
"
    .to_owned();
    for module in modules {
        let _ = writeln!(file, "        {module}");
    }
    file
}

fn report(machines: &Machines) -> String {
    let mut by_processor: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
    for machine in machines.covered() {
        let models = by_processor.entry(&machine.processor).or_default();
        models.insert(machine.model.as_str());
    }
    let mut lacks: BTreeMap<_, u32> = BTreeMap::new();
    for machine in &machines.complete {
        if let (Some(device), 1) = (machine.missing.first(), machine.missing.len()) {
            *lacks.entry(device).or_default() += 1;
        }
    }
    let mut file = format!(
        "\
# Machines with a 64-bit ARM processor

Written by `cargo xtask machines` from the kernel of the image ([ADR 0059](adr/0059-arm-machines-from-device-trees.md)). The numbers count device trees: a machine may have several, one for each version of its board.

{} machines have storage, a USB port, a screen or an output for one, and a GPU with OpenGL ES 3. The image has the drivers of all four for {} of them. **None is known to work until someone tries it**, and each needs firmware that starts UEFI programs from a USB drive, its own or one that Hearth provides. The Anbernic handhelds with an Allwinner H700 are not here: they have an image of their own, with another kernel, and none has been tried either ([ADR 0069](adr/0069-a-family-with-a-kernel-of-its-own.md), [first try](first-try-h700.md)).

## Expected to start

| Processor | Machines |
|---|---|
",
        machines.complete.len(),
        machines.covered().count()
    );
    for (processor, models) in by_processor {
        let models: Vec<_> = models.into_iter().collect();
        let _ = writeln!(file, "| `{processor}` | {} |", models.join("; "));
    }
    file.push_str(
        "
## One step away

Machines that lack a single driver, or a single file of firmware for their GPU.

| Device or file | Machines |
|---|---|
",
    );
    let mut lacks: Vec<_> = lacks.into_iter().collect();
    lacks.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
    for (device, count) in lacks {
        let _ = writeln!(file, "| `{device}` | {count} |");
    }
    file.push_str(
        "
## Left out

By the first thing they lack in their device tree.

| Reason | Machines |
|---|---|
",
    );
    for (reason, count) in &machines.left_out {
        let _ = writeln!(file, "| {} | {count} |", reason.as_str());
    }
    file
}

#[cfg(test)]
mod tests {
    use dtoolkit::model::{DeviceTree, DeviceTreeNode, DeviceTreeNodeBuilder, DeviceTreeProperty};

    use super::*;

    fn node(name: &str, properties: &[(&str, &[u8])]) -> Result<DeviceTreeNodeBuilder> {
        let mut node = DeviceTreeNode::builder(name)?;
        for &(name, value) in properties {
            node = node.property(DeviceTreeProperty::new(name, value)?);
        }
        Ok(node)
    }

    const CLOCKS: &[u8] = &[0, 0, 0, 1];
    const GPU_CLOCK: &[u8] = &[0, 0, 0, 1, 0, 0, 0, 7];
    const PANEL_END: &[u8] = &[0, 0, 0, 2];
    const DISPLAY_END: &[u8] = &[0, 0, 0, 3];
    const ONE: &[u8] = &[0, 0, 0, 1];

    /// A machine whose GPU has a clock, and whose display has a panel.
    fn blob(panel: &[u8], gpu: &[u8], panel_status: &[u8]) -> Result<Vec<u8>> {
        let link = |name, phandle, end| -> Result<_> {
            let end = node(
                "endpoint",
                &[("phandle", phandle), ("remote-endpoint", end)],
            )?;
            Ok(DeviceTreeNode::builder(name)?.child(end.build()).build())
        };
        let mut tree = DeviceTree::new();
        let root = tree.find_node_mut("/").context("no root")?;
        root.add_property(DeviceTreeProperty::new("model", b"Tablet\0".as_slice())?);
        root.add_property(DeviceTreeProperty::new(
            "compatible",
            b"maker,tablet\0maker,chip\0".as_slice(),
        )?);
        for child in [
            node(
                "clock-controller@1",
                &[
                    ("compatible", b"maker,clocks\0"),
                    ("phandle", CLOCKS),
                    ("#clock-cells", ONE),
                ],
            )?,
            node("gpu@2", &[("compatible", gpu), ("clocks", GPU_CLOCK)])?
                .child(node("zap-shader", &[("firmware-name", b"maker/gpu.mbn\0")])?.build()),
            node("mmc@3", &[("compatible", b"maker,mmc-v2\0maker,mmc\0")])?,
            node("usb@4", &[("compatible", b"other,usb\0")])?,
            node("usb@6", &[("compatible", b"maker,usb\0")])?,
            node(
                "display-controller@5",
                &[("compatible", b"maker,display\0")],
            )?
            .child(link("port", DISPLAY_END, PANEL_END)?),
            node("panel", &[("compatible", panel), ("status", panel_status)])?.child(link(
                "port",
                PANEL_END,
                DISPLAY_END,
            )?),
        ] {
            root.add_child(child.build());
        }
        Ok(tree.to_dtb())
    }

    /// The packages of a kernel that has the driver of every device of the machine.
    fn packages(blob: &[u8]) -> Result<tempfile::TempDir> {
        let packages = tempfile::tempdir()?;
        for (path, content) in [
            ("boot/Image", b"\x01maker,mmc\0maker,usb\0".as_slice()),
            ("boot/dtbs/maker/tablet.dtb", blob),
            ("boot/dtbs/maker/tablet-el2.dtb", blob),
            (
                "usr/lib/modules/7/modules.builtin.modinfo",
                b"clk.alias=of:N*T*Cmaker,clocksC*\0clk.license=GPL\0",
            ),
            (
                "usr/lib/modules/7/modules.dep",
                b"kernel/gpio-shared.ko:\nkernel/gpu-drm.ko:\nkernel/gpu-power.ko:\nkernel/panel-thin.ko:\n",
            ),
            (
                "usr/lib/modules/7/modules.alias",
                b"# Aliases\nalias of:N*T*Cmaker,gpuC* gpu_drm\n\
                  alias of:N*T*Cmaker,gpu gpu_drm\nalias usb:v1 other\n\
                  alias of:N*T*Cmaker,panel panel_thin\n\
                  alias auxiliary:gpu_drm.power gpu_power\n\
                  alias auxiliary:gpiolib.shared gpio_shared\n",
            ),
            (
                "usr/lib/modules/7/kernel/gpu-drm.ko",
                b"\x7fELF\0maker,display\0",
            ),
            ("usr/lib/modules/7/kernel/gpio-shared.ko", b"\x7fELF\0"),
            ("usr/lib/modules/7/kernel/gpu-power.ko", b"\x7fELF\0"),
            ("usr/lib/modules/7/kernel/panel-thin.ko", b"\x7fELF\0"),
            ("usr/lib/firmware/maker/gpu.mbn.zst", b""),
        ] {
            let path = packages.path().join(path);
            fs::create_dir_all(path.parent().context("no parent")?)?;
            fs::write(path, content)?;
        }
        Ok(packages)
    }

    #[test]
    fn a_machine_is_covered_with_the_modules_of_all_it_depends_on() -> Result<()> {
        let blob = blob(b"maker,panel\0", b"maker,gpu\0", b"okay\0")?;
        let machines = Machines::read(packages(&blob)?.path())?;
        let [machine] = machines.complete.as_slice() else {
            bail!("{} machines", machines.complete.len());
        };
        assert_eq!(machine.missing, BTreeSet::new());
        assert!(modules(&machines).ends_with(
            "=\n        gpio-shared\n        gpu-drm\n        gpu-power\n        panel-thin\n"
        ));
        let report = report(&machines);
        assert!(report.contains("all four for 1 of them"));
        assert!(report.contains("| `maker,chip` | Tablet |\n"));
        Ok(())
    }

    #[test]
    fn a_machine_that_lacks_something_is_not_covered() -> Result<()> {
        let blob = blob(b"other,panel\0", b"maker,gpu\0", b"okay\0")?;
        let packages = packages(&blob)?;
        let machines = Machines::read(packages.path())?;
        assert!(report(&machines).contains("all four for 0 of them"));
        assert!(report(&machines).contains("| `other,panel` | 1 |\n"));
        assert!(modules(&machines).ends_with("KernelInitrdModules=\n"));

        fs::remove_file(packages.path().join("usr/lib/firmware/maker/gpu.mbn.zst"))?;
        let machines = Machines::read(packages.path())?;
        let missing: Vec<_> = machines
            .complete
            .iter()
            .flat_map(|machine| &machine.missing)
            .collect();
        assert_eq!(missing, ["maker/gpu.mbn", "other,panel"]);
        Ok(())
    }

    #[test]
    fn a_machine_without_a_screen_or_with_an_old_gpu_is_left_out() -> Result<()> {
        for (gpu, panel, expected) in [
            (
                b"maker,gpu\0".as_slice(),
                b"disabled\0".as_slice(),
                LeftOut::Screen,
            ),
            (b"maker,gpu\0arm,mali-450\0", b"okay\0", LeftOut::OldGpu),
        ] {
            let blob = blob(b"maker,panel\0", gpu, panel)?;
            let kernel = Kernel::read(packages(&blob)?.path())?;
            let machine = Machine::read(&Tree::parse(&blob)?, &kernel);
            assert_eq!(machine.err(), Some(expected));
        }
        Ok(())
    }
}
