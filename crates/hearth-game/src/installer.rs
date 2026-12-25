//! The installers of Windows games that Hearth knows how to run.

/// The tool an installer was made with, which says how to have it install unattended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InstallerKind {
    Nsis,
    InnoSetup,
    /// A package of Windows Installer.
    Msi,
}

impl InstallerKind {
    /// The value of the `{installer_kind}` placeholder.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Nsis => "nsis",
            Self::InnoSetup => "inno",
            Self::Msi => "msi",
        }
    }
}
