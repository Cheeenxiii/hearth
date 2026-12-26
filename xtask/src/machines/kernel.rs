//! The devices that a kernel has a driver for, and the module that holds each driver.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use memchr::memmem;

pub struct Kernel {
    /// The devices that the kernel image itself drives.
    built_in: HashSet<String>,
    /// The modules that say which devices they are for.
    modules: HashMap<String, String>,
    /// Modules that name a device without saying that they are for it: the parts of a
    /// display controller are found by its driver.
    mentions: HashMap<String, String>,
    /// The modules for the devices that another module creates, by the name of that one.
    created: HashMap<String, Vec<String>>,
    /// The modules for the devices that the kernel image creates by itself, such as a GPIO
    /// that two devices share.
    created_built_in: BTreeSet<String>,
    firmware: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Driver<'a> {
    BuiltIn,
    Module(&'a str),
}

impl Kernel {
    /// Reads the kernel of the packages unpacked in `root`.
    pub fn read(root: &Path) -> Result<Self> {
        let modules_dir = only_entry(&root.join("usr/lib/modules"))?;
        let mut kernel = Self {
            built_in: strings(&read(&root.join("boot/Image"))?).collect(),
            modules: HashMap::new(),
            mentions: HashMap::new(),
            created: HashMap::new(),
            created_built_in: BTreeSet::new(),
            firmware: root.join("usr/lib/firmware"),
        };
        let built_in = read(&modules_dir.join("modules.builtin.modinfo"))?;
        for entry in String::from_utf8_lossy(&built_in).split('\0') {
            if let Some((_, alias)) = entry.split_once(".alias=") {
                kernel.built_in.extend(device(alias));
            }
        }

        // The names of modules are written with `_` there, those of their files often with `-`.
        let mut names = HashMap::new();
        let index = read_text(&modules_dir.join("modules.dep"))?;
        for path in index.lines().filter_map(|line| line.split(':').next()) {
            let name = Path::new(path)
                .file_name()
                .and_then(|name| name.to_str()?.split('.').next())
                .with_context(|| format!("{path} has no name"))?;
            names.insert(name.replace('-', "_"), name.to_owned());
            // The identifier of a device starts with its maker's, but for the generic ones.
            for mention in strings(&read(&modules_dir.join(path))?).filter(|id| id.contains(',')) {
                kernel.mentions.entry(mention).or_insert(name.to_owned());
            }
        }
        for line in read_text(&modules_dir.join("modules.alias"))?.lines() {
            let mut words = line.split(' ').skip(1);
            if let (Some(alias), Some(module)) = (words.next(), words.next())
                && let Some(name) = names.get(module)
            {
                if let Some(device) = device(alias) {
                    kernel.modules.insert(device, name.clone());
                } else if let Some(creator) = creator(alias) {
                    if let Some(creator) = names.get(creator) {
                        let created = kernel.created.entry(creator.clone()).or_default();
                        created.push(name.clone());
                    } else {
                        kernel.created_built_in.insert(name.clone());
                    }
                }
            }
        }
        ensure!(!kernel.modules.is_empty(), "no module is for a device tree");
        Ok(kernel)
    }

    /// The modules for the devices that `module` creates, which no device tree lists.
    pub fn created_by(&self, module: &str) -> &[String] {
        self.created.get(module).map_or(&[], Vec::as_slice)
    }

    /// The modules for the devices that the kernel image may create on any machine.
    pub fn created_built_in(&self) -> &BTreeSet<String> {
        &self.created_built_in
    }

    pub fn has_firmware(&self, name: &str) -> bool {
        // The files are compressed in some packages.
        ["", ".zst"]
            .iter()
            .any(|suffix| self.firmware.join(format!("{name}{suffix}")).exists())
    }

    /// The driver of a device with these identifiers, the most precise first.
    pub fn driver(&self, compatible: &[&str]) -> Option<Driver<'_>> {
        let declared = compatible.iter().find_map(|&device| {
            if self.built_in.contains(device) {
                Some(Driver::BuiltIn)
            } else {
                Some(Driver::Module(self.modules.get(device)?))
            }
        });
        declared.or_else(|| {
            let module = compatible.iter().find_map(|&id| self.mentions.get(id));
            // A connector only tells how others are wired.
            let connector = || compatible.iter().any(|id| id.ends_with("-connector"));
            module
                .map(|module| Driver::Module(module))
                .or_else(|| connector().then_some(Driver::BuiltIn))
        })
    }
}

/// The module that creates the device `alias` stands for: `pmic_glink` for
/// `auxiliary:pmic_glink.altmode`.
fn creator(alias: &str) -> Option<&str> {
    Some(alias.strip_prefix("auxiliary:")?.split_once('.')?.0)
}

/// The identifier that `alias` stands for: `qcom,adreno` for `of:N*T*Cqcom,adreno`, and
/// `pci1de4,1` for `pci:v00001DE4d00000001sv*sd*bc*sc*i*`.
fn device(alias: &str) -> Option<String> {
    if let Some(alias) = alias.strip_prefix("pci:v") {
        let number = |text: Option<&str>| u32::from_str_radix(text?, 16).ok();
        let maker = number(alias.get(..8))?;
        let device = number(alias.get(8..)?.strip_prefix('d')?.get(..8))?;
        return Some(format!("pci{maker:x},{device:x}"));
    }
    let (_, device) = alias.strip_prefix("of:")?.split_once("T*C")?;
    Some(device.strip_suffix("C*").unwrap_or(device).to_owned())
}

/// The identifiers that `file` may hold: its texts without a space.
fn strings(file: &[u8]) -> impl Iterator<Item = String> + '_ {
    let mut start = 0;
    memmem::find_iter(file, b"\0")
        .filter_map(move |end| {
            let text = &file[start..end];
            start = end + 1;
            // A text may follow bytes that are none.
            let from = text.iter().rposition(|&byte| !byte.is_ascii_graphic());
            str::from_utf8(&text[from.map_or(0, |at| at + 1)..]).ok()
        })
        .filter(|text| (4..64).contains(&text.len()))
        .map(str::to_owned)
}

fn only_entry(dir: &Path) -> Result<PathBuf> {
    let entries: Vec<_> = fs::read_dir(dir)
        .and_then(Iterator::collect)
        .with_context(|| format!("cannot list {}", dir.display()))?;
    let [entry] = entries.as_slice() else {
        anyhow::bail!("{} holds {} kernels", dir.display(), entries.len());
    };
    Ok(entry.path())
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).with_context(|| format!("cannot read {}", path.display()))
}

fn read_text(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))
}
