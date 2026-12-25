//! A paired computer, as the library keeps it: a directory of its own.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::net::SocketAddr;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::library::KeyPair;

const RECORD: &str = "computer.toml";
const HOST_CERTIFICATE: &str = "computer.pem";
const CERTIFICATE: &str = "console.pem";
const KEY: &str = "console.key";

pub struct Computer {
    pub name: String,
    /// Where it last answered, over HTTPS.
    pub address: SocketAddr,
    /// To wake it, when it gave one.
    pub hardware_address: Option<[u8; 6]>,
    /// Who it is, in PEM.
    pub host_certificate: String,
    /// The certificate and the key that the console made for it alone.
    pub client: KeyPair,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    name: String,
    address: SocketAddr,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hardware_address: Option<[u8; 6]>,
}

impl Computer {
    pub fn load(directory: &Path) -> Result<Self> {
        let record = fs::read_to_string(directory.join(RECORD))?;
        let record: Record = toml::from_str(&record).map_err(invalid)?;
        Ok(Self {
            name: record.name,
            address: record.address,
            hardware_address: record.hardware_address,
            host_certificate: fs::read_to_string(directory.join(HOST_CERTIFICATE))?,
            client: KeyPair {
                certificate: fs::read_to_string(directory.join(CERTIFICATE))?,
                key: fs::read_to_string(directory.join(KEY))?,
            },
        })
    }

    /// Writes it in `directory`, which already has its client. The record comes last: without
    /// it, the directory holds a pairing that did not end.
    pub fn save(&self, directory: &Path) -> Result<()> {
        let record = Record {
            name: self.name.clone(),
            address: self.address,
            hardware_address: self.hardware_address,
        };
        let record = toml::to_string(&record).map_err(invalid)?;
        write(directory, HOST_CERTIFICATE, &self.host_certificate)?;
        write(directory, RECORD, &record)
    }
}

impl KeyPair {
    /// Writes it in `directory`, which has no other.
    pub fn save(&self, directory: &Path) -> Result<()> {
        write(directory, CERTIFICATE, &self.certificate)?;
        write(directory, KEY, &self.key)
    }
}

/// Creates a file that only its owner reads, and that a power cut leaves there.
fn write(directory: &Path, file: &str, contents: &str) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(directory.join(file))?;
    file.write_all(contents.as_bytes())?;
    file.sync_all()?;
    Ok(File::open(directory)?.sync_all()?)
}

fn invalid(error: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn a_computer_is_kept_whole_and_private() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        for hardware_address in [Some([1, 2, 3, 4, 5, 6]), None] {
            let directory = directory.path().join(format!("{hardware_address:?}"));
            fs::create_dir(&directory)?;
            let computer = Computer {
                name: "Office".to_owned(),
                address: "192.168.1.20:47984".parse()?,
                hardware_address,
                host_certificate: "host".to_owned(),
                client: KeyPair {
                    certificate: "certificate".to_owned(),
                    key: "key".to_owned(),
                },
            };
            computer.client.save(&directory)?;
            assert!(
                Computer::load(&directory).is_err(),
                "the pairing did not end"
            );
            computer.save(&directory)?;
            let kept = Computer::load(&directory)?;
            assert_eq!(kept.name, computer.name);
            assert_eq!(kept.address, computer.address);
            assert_eq!(kept.hardware_address, hardware_address);
            assert_eq!(kept.host_certificate, computer.host_certificate);
            assert_eq!(kept.client.certificate, computer.client.certificate);
            assert_eq!(kept.client.key, computer.client.key);
            let key = fs::metadata(directory.join(KEY))?;
            assert_eq!(key.permissions().mode() & 0o777, 0o600);
            assert!(
                computer.client.save(&directory).is_err(),
                "one is there already"
            );
        }
        Ok(())
    }
}
