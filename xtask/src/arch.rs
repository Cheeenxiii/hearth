//! What an image differs by from one processor to the other. An image is built, updated and
//! started on a machine with the processor it is for.

/// The processors Hearth has an image for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arch {
    X86_64,
    Arm64,
}

impl Arch {
    pub const ALL: [Self; 2] = [Self::X86_64, Self::Arm64];

    /// That of this machine.
    pub const HOST: Self = if cfg!(target_arch = "aarch64") {
        Self::Arm64
    } else if cfg!(target_arch = "x86_64") {
        Self::X86_64
    } else {
        panic!("Hearth has no image for this processor")
    };

    /// As systemd and mkosi name it.
    pub fn name(self) -> &'static str {
        match self {
            Self::X86_64 => "x86-64",
            Self::Arm64 => "arm64",
        }
    }

    /// As the names of the boot loader's files end, `systemd-boot<suffix>.efi` for one.
    pub fn efi_suffix(self) -> &'static str {
        match self {
            Self::X86_64 => "x64",
            Self::Arm64 => "aa64",
        }
    }

    /// GPT type of the system partition, `usr-<name>`.
    pub fn system_partition(self) -> &'static str {
        match self {
            Self::X86_64 => "8484680C-9521-48C6-9C11-B0720656F69E",
            Self::Arm64 => "B0E01050-EE5F-4390-949A-9101B17104E9",
        }
    }

    /// Numbers of the partitions of each slot on an installed disk: the hash tree, then the
    /// system. On ARM, what a Chromebook starts comes before them.
    pub fn slots(self) -> [[u8; 2]; 2] {
        match self {
            Self::X86_64 => [[2, 3], [4, 5]],
            Self::Arm64 => [[3, 4], [5, 6]],
        }
    }

    /// The first serial port of its virtual machine, as the kernel names it.
    pub fn serial_port(self) -> &'static str {
        match self {
            Self::X86_64 => "ttyS0",
            Self::Arm64 => "ttyAMA0",
        }
    }
}
