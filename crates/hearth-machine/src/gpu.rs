//! The raw power of a GPU: its units, times what a unit does in a cycle, times its highest
//! clock. Each kernel driver counts different things, so each has its reading here, which
//! holds what a unit is for that driver. No chip is named.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail, ensure};
use rustix::fs::{major, minor};

use crate::drm;

/// A GPU by its render node.
pub struct Gpu {
    /// Its directory in sysfs.
    device: PathBuf,
    node: PathBuf,
}

/// What a driver says of its GPU, in the terms of all.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Shaders {
    units: u32,
    /// The operations on 32-bit floats that a unit does in a cycle, a multiplication and the
    /// addition that follows it being two.
    operations: u32,
    /// The highest clock, in megahertz.
    clock: u32,
}

impl Shaders {
    /// In billions of operations a second.
    fn power(self) -> anyhow::Result<u32> {
        let power =
            u64::from(self.units) * u64::from(self.operations) * u64::from(self.clock) / 1000;
        ensure!(power > 0, "the driver reports {self:?}");
        Ok(u32::try_from(power)?)
    }
}

impl Gpu {
    /// The GPU whose render node has the number `device`, in the sysfs mounted at `sys`.
    pub fn of_device(sys: &Path, device: u64) -> anyhow::Result<Gpu> {
        let entry = sys.join(format!("dev/char/{}:{}", major(device), minor(device)));
        let uevent = fs::read_to_string(entry.join("uevent"))
            .with_context(|| format!("no device {}", entry.display()))?;
        let name = uevent
            .lines()
            .find_map(|line| line.strip_prefix("DEVNAME="))
            .filter(|name| name.starts_with("dri/renderD"))
            .context("the GPU has no render node")?;
        Ok(Gpu {
            device: entry.join("device"),
            node: Path::new("/dev").join(name),
        })
    }

    /// In billions of operations a second.
    pub fn power(&self) -> anyhow::Result<u32> {
        let driver = fs::read_link(self.device.join("driver")).context("no driver")?;
        let driver = driver.file_name().context("no driver")?;
        let shaders = match driver.to_str() {
            Some("amdgpu") => amdgpu(drm::amdgpu_units(&self.open()?)?)?,
            Some("i915") => i915(drm::i915_units(&self.open()?)?, &self.device)?,
            Some("xe") => xe(&drm::xe_topology(&self.open()?)?, &self.device)?,
            Some("nouveau") => nouveau(drm::nouveau_units(&self.open()?)?)?,
            _ => bail!("no reading for the driver {}", driver.display()),
        };
        shaders.power()
    }

    fn open(&self) -> anyhow::Result<File> {
        File::options()
            .read(true)
            .write(true)
            .open(&self.node)
            .with_context(|| format!("cannot open {}", self.node.display()))
    }
}

/// A compute unit of amdgpu does 64 multiplications and additions in a cycle.
fn amdgpu((units, kilohertz): (u32, u64)) -> anyhow::Result<Shaders> {
    Ok(Shaders {
        units,
        operations: 128,
        clock: u32::try_from(kilohertz / 1000)?,
    })
}

/// An execution unit of i915 does 8 multiplications and additions in a cycle.
fn i915(units: i32, device: &Path) -> anyhow::Result<Shaders> {
    let card = card(device)?;
    Ok(Shaders {
        units: u32::try_from(units)?,
        operations: 16,
        clock: number(&card.join("gt_RP0_freq_mhz"))?,
    })
}

/// The name of the primary node changes from one start to the next.
fn card(device: &Path) -> anyhow::Result<PathBuf> {
    fs::read_dir(device.join("drm"))?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("card"))
        })
        .context("the GPU has no primary node")
}

/// The masks of xe that count: the groups of units that draw, and the units of each group.
const XE_DSS_GEOMETRY: u16 = 1;
const XE_EU_PER_DSS: u16 = 4;
const XE_SIMD16_EU_PER_DSS: u16 = 5;

/// An execution unit of xe does 8 multiplications and additions in a cycle, or 16: the kind of
/// the mask tells. The first graphics unit is the one that draws, and has no number but 0.
fn xe(masks: &[u8], device: &Path) -> anyhow::Result<Shaders> {
    let mut groups = 0;
    let mut units = None;
    let mut rest = masks;
    while let Some((header, after)) = rest.split_first_chunk::<8>() {
        let [gt_low, gt_high, kind_low, kind_high, length @ ..] = *header;
        let length = u32::from_ne_bytes(length) as usize;
        let (mask, after) = after
            .split_at_checked(length)
            .context("the driver's list of units is cut")?;
        rest = after;
        if u16::from_ne_bytes([gt_low, gt_high]) != 0 {
            continue;
        }
        let count = mask.iter().map(|byte| byte.count_ones()).sum();
        match u16::from_ne_bytes([kind_low, kind_high]) {
            XE_DSS_GEOMETRY => groups = count,
            XE_EU_PER_DSS => units = Some((count, 16)),
            XE_SIMD16_EU_PER_DSS => units = Some((count, 32)),
            _ => {}
        }
    }
    let (units, operations) = units.context("the driver counts no units")?;
    Ok(Shaders {
        units: groups * units,
        operations,
        clock: number(&device.join("tile0/gt0/freq0/rp0_freq"))?,
    })
}

/// The first chipsets of nouveau whose firmware raises the clock, those of Turing, and the
/// first whose units are twice as wide, those of Ampere.
const NOUVEAU_TURING: u64 = 0x160;
const NOUVEAU_AMPERE: u64 = 0x170;

/// In megahertz. nouveau reports no clock. This one is below the highest clock that the
/// specifications give for nearly every card since Turing, so a game starts smaller than it
/// could rather than larger (ADR 0080).
const NOUVEAU_CLOCK: u32 = 900;

/// A unit of nouveau is a pair of processors, each of which does 64 multiplications and
/// additions in a cycle, or 128. Earlier cards stay at the clock they start with, which is
/// unknown.
fn nouveau((chipset, units): (u64, u64)) -> anyhow::Result<Shaders> {
    ensure!(
        chipset >= NOUVEAU_TURING,
        "nouveau does not raise the clock of the chipset {chipset:#x}"
    );
    Ok(Shaders {
        // The byte before them counts the groups of units.
        units: u32::try_from(units >> 8 & 0xffff)?,
        operations: if chipset < NOUVEAU_AMPERE { 256 } else { 512 },
        clock: NOUVEAU_CLOCK,
    })
}

fn number(path: &Path) -> anyhow::Result<u32> {
    fs::read_to_string(path)
        .map_err(anyhow::Error::from)
        .and_then(|text| Ok(text.trim().parse()?))
        .with_context(|| format!("cannot read {}", path.display()))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use rustix::fs::makedev;

    use super::*;

    /// A device in sysfs with one file.
    fn device(path: &str, contents: &str) -> anyhow::Result<tempfile::TempDir> {
        let device = tempfile::tempdir()?;
        let file = device.path().join(path);
        fs::create_dir_all(file.parent().context("no directory")?)?;
        fs::write(file, contents)?;
        Ok(device)
    }

    fn mask(gt: u16, kind: u16, bytes: &[u8]) -> Vec<u8> {
        let length = bytes.len() as u32;
        [
            &gt.to_ne_bytes()[..],
            &kind.to_ne_bytes(),
            &length.to_ne_bytes(),
            bytes,
        ]
        .concat()
    }

    /// The Steam Deck: 8 units at 1.6 GHz, 1.6 teraflops by its specifications.
    #[test]
    fn a_unit_of_amdgpu_does_128_operations() -> anyhow::Result<()> {
        assert_eq!(amdgpu((8, 1_600_000))?.power()?, 1638);
        Ok(())
    }

    /// The UHD Graphics 620: 24 units at 1.15 GHz.
    #[test]
    fn a_unit_of_i915_does_16_operations() -> anyhow::Result<()> {
        let device = device("drm/card1/gt_RP0_freq_mhz", "1150\n")?;
        fs::create_dir(device.path().join("drm/renderD128"))?;
        assert_eq!(i915(24, device.path())?.power()?, 441);
        Ok(())
    }

    /// The Arc 140V, of 8 groups of 8 units of 16 lanes at 2.05 GHz, and the Arc A380, of 8
    /// groups of 16 units of 8 lanes at 2.45 GHz.
    #[test]
    fn a_unit_of_xe_has_the_width_that_the_driver_reports() -> anyhow::Result<()> {
        for (clock, kind, units, power) in [
            ("2050\n", XE_SIMD16_EU_PER_DSS, [0xff, 0x00], 4198),
            ("2450\n", XE_EU_PER_DSS, [0xff, 0xff], 5017),
        ] {
            let device = device("tile0/gt0/freq0/rp0_freq", clock)?;
            let masks = [
                mask(0, XE_DSS_GEOMETRY, &[0xff, 0, 0, 0]),
                mask(0, 2, &[0xff, 0, 0, 0]),
                mask(0, 3, &[0x0f]),
                mask(0, kind, &units),
                // The media engine draws nothing.
                mask(1, XE_DSS_GEOMETRY, &[0, 0, 0, 0]),
                mask(1, kind, &units),
            ]
            .concat();
            assert_eq!(xe(&masks, device.path())?.power()?, power);
        }
        Ok(())
    }

    /// The GeForce GTX 1650, of 7 units, and the GeForce RTX 4060, of 12: 3.0 and 15.1 teraflops
    /// by their specifications, at clocks of 1.7 and 2.5 GHz.
    #[test]
    fn a_card_of_nouveau_is_never_taken_for_a_faster_one() -> anyhow::Result<()> {
        assert_eq!(nouveau((0x167, 7 << 8 | 2))?.power()?, 1612);
        assert_eq!(nouveau((0x197, 12 << 8 | 3))?.power()?, 5529);
        // A GeForce GTX 1080, whose clock stays low.
        assert!(nouveau((0x134, 20 << 8 | 4)).is_err());
        Ok(())
    }

    #[test]
    fn a_driver_that_says_too_little_gives_no_power() -> anyhow::Result<()> {
        let unlocked = device("tile0/gt0/freq0/rp0_freq", "2050\n")?;
        let geometry = mask(0, XE_DSS_GEOMETRY, &[0xff]);
        assert!(xe(&geometry, unlocked.path()).is_err());
        assert!(xe(&geometry[..8], unlocked.path()).is_err());
        assert!(amdgpu((0, 0))?.power().is_err());
        assert!(nouveau((0x197, 0))?.power().is_err());
        assert!(i915(24, unlocked.path()).is_err());
        Ok(())
    }

    #[test]
    fn a_gpu_is_found_by_its_render_node() -> anyhow::Result<()> {
        let sys = tempfile::tempdir()?;
        let gpu = |minor| Gpu::of_device(sys.path(), makedev(226, minor));
        for (minor, name) in [(0, "dri/card0"), (128, "dri/renderD128")] {
            let device = sys.path().join(format!("dev/char/226:{minor}/device"));
            fs::create_dir_all(&device)?;
            fs::write(
                device.with_file_name("uevent"),
                format!("MAJOR=226\nMINOR={minor}\nDEVNAME={name}\nDEVTYPE=drm_minor\n"),
            )?;
            symlink("../../../bus/pci/drivers/virtio-pci", device.join("driver"))?;
        }
        assert!(gpu(0).is_err());
        assert!(gpu(129).is_err());
        let gpu = gpu(128)?;
        assert_eq!(gpu.node, Path::new("/dev/dri/renderD128"));
        let error = gpu.power().map_err(|error| error.to_string());
        assert_eq!(
            error,
            Err("no reading for the driver virtio-pci".to_owned())
        );
        Ok(())
    }
}
