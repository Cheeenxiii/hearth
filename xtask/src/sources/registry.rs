//! The part of the OCI distribution protocol that keeps the sources in a container registry.
//! A publication is a manifest that names its components by their hash, so those that two
//! publications share are stored once.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::{output, spawn_error};

const MANIFEST: &str = "application/vnd.oci.image.manifest.v1+json";
const ARTIFACT: &str = "application/vnd.hearth.sources.v1";
const ARCHIVE: &str = "application/vnd.oci.image.layer.v1.tar+zstd";

/// The configuration that the protocol asks for, which an artifact leaves empty.
const EMPTY: &str = "application/vnd.oci.empty.v1+json";
const EMPTY_CONTENT: &str = "{}";
const EMPTY_DIGEST: &str =
    "sha256:44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a";

const TITLE: &str = "org.opencontainers.image.title";

/// What an archive was made from.
const INPUTS: &str = "org.hearth-console.sources.inputs";

/// How often an upload is tried: a connection can break in the middle of a large one.
const ATTEMPTS: u32 = 3;

pub struct Registry {
    /// `https://ghcr.io`
    server: String,
    /// `owner/name/sources`
    repository: String,
    /// The user and the password.
    account: Option<(String, String)>,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layer {
    media_type: String,
    digest: String,
    size: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    annotations: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    schema_version: u32,
    media_type: String,
    artifact_type: String,
    config: Layer,
    layers: Vec<Layer>,
}

struct Answer {
    status: u16,
    headers: String,
    body: Vec<u8>,
}

impl Layer {
    pub fn new(title: &str, inputs: &str, archive: &Path) -> Result<Self> {
        let hash = output(Command::new("sha256sum").arg("--").arg(archive))?;
        let hash = String::from_utf8(hash)?;
        let Some(hash) = hash.split_whitespace().next() else {
            bail!("`sha256sum` printed nothing");
        };
        Ok(Self {
            media_type: ARCHIVE.to_owned(),
            digest: format!("sha256:{hash}"),
            size: fs::metadata(archive)?.len(),
            annotations: BTreeMap::from([
                (TITLE.to_owned(), title.to_owned()),
                (INPUTS.to_owned(), inputs.to_owned()),
            ]),
        })
    }

    pub fn title(&self) -> &str {
        self.annotations.get(TITLE).map_or("", String::as_str)
    }

    pub fn inputs(&self) -> &str {
        self.annotations.get(INPUTS).map_or("", String::as_str)
    }

    pub fn size(&self) -> u64 {
        self.size
    }
}

impl Registry {
    /// `account` is the user and the password that publish. Without them it is only read.
    pub fn open(repository: &str, account: Option<(String, String)>) -> Result<Self> {
        let Some((host, repository)) = repository.split_once('/') else {
            bail!("{repository} names no registry");
        };
        // As Docker does, for a registry on this machine.
        let scheme = if host.starts_with("localhost:") {
            "http"
        } else {
            "https"
        };
        Ok(Self {
            server: format!("{scheme}://{host}"),
            repository: repository.to_owned(),
            account,
        })
    }

    /// The components of a publication, by their titles. There are none before the first one.
    pub fn layers(&self, tag: &str) -> Result<BTreeMap<String, Layer>> {
        let answer = self.manifest(tag)?;
        match answer.status {
            200 => {}
            404 => return Ok(BTreeMap::new()),
            // To someone it does not know, the registry says no more of what does not exist
            // than of what is private.
            401 | 403 if self.account.is_none() => {
                println!("{} is not public or does not exist yet", self.repository);
                return Ok(BTreeMap::new());
            }
            _ => return Err(answer.error(&format!("no manifest of {tag}"))),
        }
        let manifest: Manifest = serde_json::from_slice(&answer.body)
            .with_context(|| format!("{tag} is not a publication of sources"))?;
        Ok(manifest
            .layers
            .into_iter()
            .map(|layer| (layer.title().to_owned(), layer))
            .collect())
    }

    /// Checks that anyone can read a publication, without an account.
    pub fn check_public(&self, tag: &str) -> Result<()> {
        let anyone = Self {
            server: self.server.clone(),
            repository: self.repository.clone(),
            account: None,
        };
        let answer = anyone.manifest(tag)?;
        match answer.status {
            200 => Ok(()),
            401 | 403 | 404 => bail!(
                "the package {} is private: its page on GitHub makes it public (docs/releasing.md)",
                self.repository
            ),
            _ => Err(answer.error("the registry does not say whether the sources are public")),
        }
    }

    fn manifest(&self, tag: &str) -> Result<Answer> {
        self.request(
            &self.address(&format!("manifests/{tag}")),
            &["--header", &format!("Accept: {MANIFEST}")],
        )
    }

    /// Uploads the archive of `layer`, unless the registry has it.
    pub fn upload(&self, layer: &Layer, archive: &Path) -> Result<()> {
        persist(layer.title(), || self.try_upload(layer, archive))
    }

    fn try_upload(&self, layer: &Layer, archive: &Path) -> Result<()> {
        let blob = self.address(&format!("blobs/{}", layer.digest));
        if self.request(&blob, &["--head"])?.status == 200 {
            return Ok(());
        }
        let uploads = self.address("blobs/uploads/");
        let answer = self.request(&uploads, &["--request", "POST"])?;
        let Some(location) = answer.header("location").filter(|_| answer.status == 202) else {
            return Err(answer.error("the registry takes no upload"));
        };
        let location = if location.starts_with('/') {
            format!("{}{location}", self.server)
        } else {
            location.to_owned()
        };
        let separator = if location.contains('?') { '&' } else { '?' };
        let answer = self.request(
            &format!("{location}{separator}digest={}", layer.digest),
            &[
                "--header",
                "Content-Type: application/octet-stream",
                "--upload-file",
                &archive.display().to_string(),
            ],
        )?;
        if answer.status != 201 {
            return Err(answer.error("the registry refused the archive"));
        }
        Ok(())
    }

    /// Gives `tag` the components `layers`, which the registry has.
    pub fn publish(&self, tag: &str, layers: &[Layer]) -> Result<()> {
        let work = tempfile::tempdir()?;
        let empty = work.path().join("empty");
        fs::write(&empty, EMPTY_CONTENT)?;
        let config = Layer {
            media_type: EMPTY.to_owned(),
            digest: EMPTY_DIGEST.to_owned(),
            size: EMPTY_CONTENT.len() as u64,
            annotations: BTreeMap::new(),
        };
        self.upload(&config, &empty)?;

        let manifest = work.path().join("manifest");
        fs::write(
            &manifest,
            serde_json::to_vec(&Manifest {
                schema_version: 2,
                media_type: MANIFEST.to_owned(),
                artifact_type: ARTIFACT.to_owned(),
                config,
                layers: layers.to_vec(),
            })?,
        )?;
        let answer = persist(tag, || {
            self.request(
                &self.address(&format!("manifests/{tag}")),
                &[
                    "--header",
                    &format!("Content-Type: {MANIFEST}"),
                    "--upload-file",
                    &manifest.display().to_string(),
                ],
            )
        })?;
        if answer.status != 201 {
            return Err(answer.error(&format!("the registry refused {tag}")));
        }
        println!("published {}:{tag}", self.repository);
        Ok(())
    }

    fn address(&self, path: &str) -> String {
        format!("{}/v2/{}/{path}", self.server, self.repository)
    }

    /// Asks for `address` with a token. The registry's tokens last a few minutes,
    /// so each request has its own.
    fn request(&self, address: &str, arguments: &[&str]) -> Result<Answer> {
        let authorization = self
            .token()?
            .map(|token| format!("header = \"Authorization: Bearer {token}\"\n"));
        curl(address, arguments, &authorization.unwrap_or_default())
    }

    /// A token to read, and to publish with an account, unless the registry asks for none.
    fn token(&self) -> Result<Option<String>> {
        #[derive(Deserialize)]
        struct Token {
            token: String,
        }

        let answer = curl(&format!("{}/v2/", self.server), &[], "")?;
        if answer.status == 200 {
            return Ok(None);
        }
        let challenge = answer.header("www-authenticate").unwrap_or_default();
        let (Some(realm), Some(service)) = (
            parameter(challenge, "realm"),
            parameter(challenge, "service"),
        ) else {
            return Err(answer.error("the registry does not say who gives its tokens"));
        };
        let actions = if self.account.is_some() {
            "pull,push"
        } else {
            "pull"
        };
        let account = self
            .account
            .as_ref()
            .map(|(user, password)| format!("user = \"{user}:{password}\"\n"));
        let answer = curl(
            &format!(
                "{realm}?service={service}&scope=repository:{}:{actions}",
                self.repository
            ),
            &[],
            &account.unwrap_or_default(),
        )?;
        match answer.status {
            200 => {
                let token: Token = serde_json::from_slice(&answer.body)
                    .context("the registry's token is not as expected")?;
                Ok(Some(token.token))
            }
            // The request itself then says what is refused.
            401 | 403 if self.account.is_none() => Ok(None),
            _ => Err(answer.error("the registry gives no token")),
        }
    }
}

/// Tries `send` again when it fails.
fn persist<T>(what: &str, send: impl Fn() -> Result<T>) -> Result<T> {
    let mut attempt = 1;
    loop {
        match send() {
            Err(err) if attempt < ATTEMPTS => {
                eprintln!("{what}: {err:#}, trying again");
                attempt += 1;
            }
            result => return result,
        }
    }
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.lines().find_map(|line| {
            let (header, value) = line.split_once(':')?;
            header.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }

    fn error(&self, what: &str) -> anyhow::Error {
        anyhow::anyhow!(
            "{what}: {} {}",
            self.status,
            String::from_utf8_lossy(&self.body).trim()
        )
    }
}

/// The value of `name` in `Bearer realm="…",service="…"`.
fn parameter<'a>(challenge: &'a str, name: &str) -> Option<&'a str> {
    let start = challenge.find(&format!("{name}=\""))? + name.len() + 2;
    challenge[start..].split('"').next()
}

/// Asks for `address`. `secrets` is configuration that other processes must not see among the
/// arguments.
fn curl(address: &str, arguments: &[&str], secrets: &str) -> Result<Answer> {
    let work = tempfile::tempdir()?;
    let (headers, body) = (work.path().join("headers"), work.path().join("body"));
    let mut curl = Command::new("curl")
        .args(["--silent", "--show-error", "--retry", "5"])
        .args([
            "--connect-timeout",
            "30",
            "--speed-limit",
            "1000",
            "--speed-time",
            "120",
        ])
        .args(["--config", "-", "--write-out", "%{http_code}"])
        .arg("--dump-header")
        .arg(&headers)
        .arg("--output")
        .arg(&body)
        .args(arguments)
        .arg(address)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|err| spawn_error("curl", err))?;
    if let Some(mut stdin) = curl.stdin.take() {
        stdin.write_all(secrets.as_bytes())?;
    }
    let result = curl.wait_with_output()?;
    ensure!(
        result.status.success(),
        "`curl` failed with {} for {address}",
        result.status
    );
    Ok(Answer {
        status: String::from_utf8(result.stdout)?.parse()?,
        headers: fs::read_to_string(&headers)?,
        // Without content there is no file.
        body: fs::read(&body).unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registry_says_who_gives_its_tokens() {
        let answer = Answer {
            status: 401,
            headers: "HTTP/2 401\r\nWWW-Authenticate: Bearer realm=\"https://ghcr.io/token\",\
                      service=\"ghcr.io\"\r\n\r\n"
                .to_owned(),
            body: Vec::new(),
        };
        let challenge = answer.header("www-authenticate").unwrap_or_default();
        assert_eq!(parameter(challenge, "realm"), Some("https://ghcr.io/token"));
        assert_eq!(parameter(challenge, "service"), Some("ghcr.io"));
        assert_eq!(parameter(challenge, "scope"), None);
    }

    #[test]
    fn a_layer_has_the_hash_of_its_archive() -> Result<()> {
        let archive = tempfile::NamedTempFile::new()?;
        fs::write(archive.path(), EMPTY_CONTENT)?;
        let layer = Layer::new("arch/tool-1.2-3.tar.zst", "1", archive.path())?;
        assert_eq!(layer.digest, EMPTY_DIGEST);
        assert_eq!(layer.size(), 2);
        assert_eq!(layer.title(), "arch/tool-1.2-3.tar.zst");
        assert_eq!(layer.inputs(), "1");
        Ok(())
    }
}
