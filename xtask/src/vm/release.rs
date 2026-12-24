//! The latest release of Hearth, published in the network of the guest in place of the
//! one on GitHub: `tests/online/release.py` serves it, with a certificate of its own.

use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};

use crate::{repo_root, run_command};

/// The server from which the image downloads its updates.
pub const HOST: &str = "github.com";
/// Its address in the network of the guest, which QEMU answers for.
pub const ADDRESS: &str = "10.0.2.100";

pub struct Release {
    /// The certificate that the guest has to trust, in PEM.
    pub certificate: String,
    /// What QEMU runs for each connection to the server.
    pub command: String,
}

impl Release {
    /// Publishes the files in `update`; `identity` is where the certificate and the key of
    /// the server go.
    pub fn publish(update: &Path, identity: &Path) -> Result<Self> {
        run_command(
            Command::new("openssl")
                .args(["req", "-x509", "-noenc", "-days", "2"])
                .args(["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256"])
                .args(["-subj", &format!("/CN={HOST}")])
                .args(["-addext", &format!("subjectAltName=DNS:{HOST}")])
                .arg("-keyout")
                .arg(identity)
                .arg("-out")
                .arg(identity.with_extension("crt")),
        )?;
        let certificate = fs::read_to_string(identity.with_extension("crt"))
            .context("failed to read the certificate of the server")?;
        let key = fs::read_to_string(identity).context("failed to read the key of the server")?;
        fs::write(identity, format!("{certificate}{key}"))
            .with_context(|| format!("failed to write {}", identity.display()))?;
        let server = repo_root().join("tests/online/release.py");
        let update = std::path::absolute(update).context("invalid update path")?;
        let command = format!(
            "python3 '{}' '{}' '{}'",
            server.display(),
            update.display(),
            identity.display()
        );
        Ok(Self {
            certificate,
            command,
        })
    }
}
