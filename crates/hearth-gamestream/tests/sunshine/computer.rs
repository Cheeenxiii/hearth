//! A Sunshine of its own for a test, and what its player does in its page.

use std::fs::{self, File};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use tempfile::TempDir;

const TIMEOUT: Duration = Duration::from_secs(30);
const ACCOUNT: &str = "player:password";

pub struct Computer {
    pub name: &'static str,
    /// Where it answers in clear. Its other ports follow from this one.
    pub port: u16,
    sunshine: Child,
    _home: TempDir,
}

impl Computer {
    /// Starts it, with its desktop, "Tower & Sons", and "Short", which soon ends by itself.
    pub fn start(name: &'static str, port: u16) -> Result<Self> {
        let home = tempfile::tempdir()?;
        let configuration = home.path().join("sunshine.conf");
        let programs = home.path().join("apps.json");
        fs::write(
            &programs,
            json!({ "env": {}, "apps": [
                { "name": "Desktop" },
                { "name": "Tower & Sons", "cmd": "sleep 60" },
                { "name": "Short", "cmd": "sleep 8" },
            ] })
            .to_string(),
        )?;
        fs::write(
            &configuration,
            format!(
                "sunshine_name = {name}\nport = {port}\nfile_apps = {}\n\
                 capture = x11\nencoder = software\nsystem_tray = disabled\n",
                programs.display()
            ),
        )?;
        let sunshine = |log: &str| -> Result<Command> {
            let mut sunshine = Command::new("sunshine");
            let log = File::create(home.path().join(log))?;
            sunshine
                .arg(&configuration)
                .env("HOME", home.path())
                .env_remove("XDG_CONFIG_HOME")
                .stdout(log)
                .stderr(Stdio::null());
            Ok(sunshine)
        };
        let (user, password) = ACCOUNT.split_once(':').context("an account")?;
        let status = sunshine("account.log")?
            .args(["--creds", user, password])
            .status()?;
        ensure!(status.success(), "Sunshine refused the account: {status}");
        let computer = Self {
            name,
            port,
            sunshine: sunshine("sunshine.log")?.spawn()?,
            _home: home,
        };
        let page = format!("127.0.0.1:{}", computer.page_port());
        wait("Sunshine to start", || Ok(TcpStream::connect(&page).ok()))?;
        Ok(computer)
    }

    pub fn address(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    pub fn https_port(&self) -> u16 {
        self.port - 5
    }

    fn page_port(&self) -> u16 {
        self.port + 1
    }

    /// Types the digits that a console shows, once it asks for them under its name.
    pub fn type_digits(&self, digits: &str) -> Result<()> {
        let id = wait("the console to pair", || {
            let waiting = &self.page("GET", "/api/pin", None)?["pairings"][0];
            Ok(waiting["id"].as_str().map(str::to_owned))
        })?;
        let digits = json!({ "pairing_id": id, "pin": digits, "name": "Living room" });
        self.page("POST", "/api/pin", Some(&digits))?;
        Ok(())
    }

    pub fn forget_consoles(&self) -> Result<()> {
        self.page("POST", "/api/clients/unpair-all", Some(&json!({})))?;
        Ok(())
    }

    /// Opens a program as a console that is about to show its picture does.
    pub fn launch(&self, certificate: &Path, key: &Path, number: u64) -> Result<()> {
        let query = format!(
            "uniqueid=0123456789ABCDEF&appid={number}&mode=1280x720x60&sops=0\
             &rikey=00000000000000000000000000000000&rikeyid=0&localAudioPlayMode=0"
        );
        let answer = curl(|curl| {
            curl.arg("--cert").arg(certificate).arg("--key").arg(key);
            curl.arg(format!(
                "https://127.0.0.1:{}/launch?{query}",
                self.https_port()
            ));
        })?;
        ensure!(answer.contains("status_code=\"200\""), "{answer}");
        Ok(())
    }

    /// Asks the page that the player opens on the computer.
    fn page(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value> {
        let address = format!("https://127.0.0.1:{}", self.page_port());
        let token = match body {
            Some(_) => self.page("GET", "/api/csrf-token", None)?["csrf_token"]
                .as_str()
                .map(str::to_owned),
            None => None,
        };
        let answer = curl(|curl| {
            curl.args(["--user", ACCOUNT, "--request", method]);
            if let Some(body) = body {
                curl.args(["--header", "Content-Type: application/json"]);
                curl.args(["--data", &body.to_string()]);
            }
            if let Some(token) = token {
                curl.args(["--header", &format!("X-CSRF-Token: {token}")]);
            }
            curl.arg(format!("{address}{path}"));
        })?;
        serde_json::from_str(&answer).with_context(|| format!("{path} answered {answer:?}"))
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        // Fails only once it has ended.
        let _ = self.sunshine.kill();
        let _ = self.sunshine.wait();
    }
}

fn curl(options: impl FnOnce(&mut Command)) -> Result<String> {
    let mut curl = Command::new("curl");
    // Sunshine signs its own certificate.
    curl.args(["--silent", "--show-error", "--insecure", "--noproxy", "*"]);
    options(&mut curl);
    let output = curl.stderr(Stdio::inherit()).output()?;
    ensure!(output.status.success(), "curl: {}", output.status);
    Ok(String::from_utf8(output.stdout)?)
}

fn wait<T>(what: &str, mut attempt: impl FnMut() -> Result<Option<T>>) -> Result<T> {
    let end = Instant::now() + TIMEOUT;
    loop {
        if let Some(found) = attempt()? {
            return Ok(found);
        }
        if Instant::now() > end {
            bail!("waited too long for {what}");
        }
        thread::sleep(Duration::from_millis(100));
    }
}
