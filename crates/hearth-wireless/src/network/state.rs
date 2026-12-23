//! What the shell shows and asks for.

use std::fmt;

use crate::names::clean;

/// Something the player asks for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Command {
    /// Turns the Wi-Fi radio on or off.
    SetWifi(bool),
    /// Looks for networks regularly, while their page is open.
    Scan(bool),
    /// Looks for a network by its name, which it may not announce. [`Event::Found`] answers,
    /// after two scans if there is none.
    Find(Ssid),
    /// Joins a network, in range or found by [`Command::Find`]. A known network needs no
    /// passphrase; with one, the network is joined anew, and stays known with its former
    /// passphrase until the new one works.
    Join {
        network: NetworkId,
        passphrase: Option<Passphrase>,
    },
    /// Gives up the search by name or the join under way, and leaves nothing of it. Too late,
    /// it does nothing: the state tells that the network is joined.
    CancelJoin,
    /// Leaves the current Wi-Fi network, which the console no longer joins by itself until the
    /// player joins it again. A join under way is not concerned.
    Disconnect,
    /// Forgets a known network, and leaves it.
    Forget(NetworkId),
    /// Turns the wired connection on or off.
    SetWired(bool),
}

/// What the client tells the shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// What can be shown has changed; `None` while NetworkManager does not run, which ends a
    /// join or a search by name.
    State(Option<State>),
    /// The end of [`Command::Find`]: the network of this name, to be joined, or `None` when
    /// none is in range.
    Found {
        ssid: Ssid,
        network: Option<NetworkId>,
    },
    /// A command was not carried out. A join that NetworkManager accepted and that fails later
    /// is told by [`Wifi::failure`] instead.
    Refused(Command, Refusal),
}

/// Why a command was not carried out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// NetworkManager does not run, or there is no adapter, or it is off.
    Unavailable,
    /// polkit does not allow it.
    Denied,
    /// The network is not known and needs a passphrase.
    PassphraseNeeded,
    /// Hearth cannot join this kind of network.
    Unsupported,
    /// The network is neither known, nor in range, nor found by name.
    OutOfRange,
    /// The console joined the network over WPA3, and only WPA2 is in range under its name.
    LessProtected,
    /// NetworkManager answered with an error, or not in time.
    Failed,
}

/// The networks of the console.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct State {
    /// `None` without a Wi-Fi adapter.
    pub wifi: Option<Wifi>,
    /// `None` without a wired port.
    pub wired: Option<Wired>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Wifi {
    pub enabled: bool,
    /// A hardware switch keeps the radio off, whatever `enabled` says.
    pub hardware_blocked: bool,
    /// The network in use, then those in range from the strongest to the weakest, then the
    /// known ones out of range, each by name.
    pub networks: Vec<Network>,
    pub connection: Option<Connection>,
    /// The last failure to join a network, until another command replaces it or the network is
    /// joined. NetworkManager's own attempts fail silently.
    pub failure: Option<JoinFailure>,
}

/// The access points that share a name and a kind of security.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Network {
    pub id: NetworkId,
    /// The strongest signal; `None` out of range.
    pub signal: Option<Signal>,
    pub known: bool,
}

/// What tells a network from another.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NetworkId {
    pub ssid: Ssid,
    pub security: Security,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Security {
    /// Joined without a password; encrypted or not.
    Open,
    /// WPA, WPA2 or WPA3 with a password.
    Passphrase,
    /// It asks for a user account. Hearth does not join it.
    Enterprise,
    /// WEP, which protects nothing any more. Hearth does not join it.
    Outdated,
}

impl Security {
    pub(super) fn is_supported(self) -> bool {
        matches!(self, Security::Open | Security::Passphrase)
    }
}

/// A signal strength, in steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Signal {
    Weak,
    Fair,
    Good,
}

impl Signal {
    /// How far past a threshold the strength goes before the step changes.
    const MARGIN: u8 = 5;

    /// The step of a strength in percent, given the step shown so far: a strength that wavers
    /// around a threshold does not change it.
    pub(super) fn follow(shown: Option<Signal>, strength: u8) -> Signal {
        let step = |strength| match strength {
            0..34 => Signal::Weak,
            34..67 => Signal::Fair,
            _ => Signal::Good,
        };
        let lowest = step(strength.saturating_sub(Self::MARGIN));
        let highest = step(strength.saturating_add(Self::MARGIN));
        shown.map_or(step(strength), |shown| shown.clamp(lowest, highest))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Connection {
    pub network: NetworkId,
    pub link: Link,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Link {
    Connecting,
    Connected,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct JoinFailure {
    pub network: NetworkId,
    pub reason: Failure,
}

/// Why a network could not be joined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Failure {
    WrongPassphrase,
    OutOfRange,
    /// The network was joined but gave no address.
    NoAddress,
    /// Anything else, an answer that takes too long included.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Wired {
    /// Whether a plugged cable connects, which the player can turn off.
    pub enabled: bool,
    pub link: WiredLink,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WiredLink {
    /// No cable.
    Unplugged,
    Disconnected,
    Connecting,
    Connected,
}

/// The name of a network: bytes that anyone nearby chooses. `Display` gives a text fit for the
/// screen, which two different names may share. It is never blank: a name with nothing to see
/// shows as its bytes in hexadecimal.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ssid(Vec<u8>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a network name has 1 to 32 bytes")]
pub struct InvalidSsid;

impl Ssid {
    pub fn new(bytes: impl Into<Vec<u8>>) -> Result<Ssid, InvalidSsid> {
        let bytes = bytes.into();
        if (1..=32).contains(&bytes.len()) {
            Ok(Ssid(bytes))
        } else {
            Err(InvalidSsid)
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Display for Ssid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = clean(&String::from_utf8_lossy(&self.0));
        if name.is_empty() {
            let bytes: Vec<String> = self.0.iter().map(|byte| format!("{byte:02X}")).collect();
            f.pad(&bytes.join(" "))
        } else {
            f.pad(&name)
        }
    }
}

impl fmt::Debug for Ssid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{}\"", self.0.escape_ascii())
    }
}

/// A WPA passphrase, or the 64 hexadecimal digits of a key. It is never printed.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Passphrase(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a passphrase has 8 to 63 printable ASCII characters, or 64 hexadecimal digits")]
pub struct InvalidPassphrase;

impl Passphrase {
    pub fn new(text: impl Into<String>) -> Result<Passphrase, InvalidPassphrase> {
        let text = text.into();
        let valid = match text.len() {
            8..=63 => text.bytes().all(|byte| matches!(byte, b' '..=b'~')),
            64 => text.bytes().all(|byte| byte.is_ascii_hexdigit()),
            _ => false,
        };
        if valid {
            Ok(Passphrase(text))
        } else {
            Err(InvalidPassphrase)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Passphrase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Passphrase(redacted)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passphrases_follow_wpa() {
        for valid in ["8 chars!", &"a".repeat(63), &"0aF".repeat(22)[..64]] {
            assert!(Passphrase::new(valid).is_ok(), "{valid}");
        }
        for invalid in [
            "7 chars",
            "",
            "pässword",
            "tab\there",
            &"g".repeat(64),
            &"a".repeat(65),
        ] {
            assert!(Passphrase::new(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn a_passphrase_is_never_printed() -> Result<(), Box<dyn std::error::Error>> {
        let command = Command::Join {
            network: NetworkId {
                ssid: Ssid::new("Home")?,
                security: Security::Passphrase,
            },
            passphrase: Some(Passphrase::new("correct horse")?),
        };
        let printed = format!("{command:?} {command:#?}");
        assert!(printed.contains("redacted"));
        assert!(!printed.contains("horse"));
        Ok(())
    }

    #[test]
    fn a_name_is_shown_clean_and_never_blank() -> Result<(), InvalidSsid> {
        let shown = |bytes: &[u8]| Ssid::new(bytes).map(|ssid| ssid.to_string());
        assert_eq!(shown("Café 🎮".as_bytes())?, "Café 🎮");
        assert_eq!(shown(b"a\x1b[31m\nb\0")?, "a[31m b");
        assert_eq!(shown("a\u{202e}b".as_bytes())?, "ab");
        assert_eq!(shown("  \u{61c}".as_bytes())?, "20 20 D8 9C");
        assert_eq!(shown(b"\xffx")?, "\u{fffd}x");
        assert_ne!(Ssid::new(*b"\xff")?, Ssid::new(*b"\xfe")?);
        assert!(Ssid::new([0; 33]).is_err());
        assert!(Ssid::new([]).is_err());
        Ok(())
    }

    #[test]
    fn a_wavering_signal_keeps_its_step() {
        for (shown, strength, expected) in [
            (None, 33, Signal::Weak),
            (None, 34, Signal::Fair),
            (None, 66, Signal::Fair),
            (None, 67, Signal::Good),
            (Some(Signal::Weak), 38, Signal::Weak),
            (Some(Signal::Weak), 39, Signal::Fair),
            (Some(Signal::Fair), 29, Signal::Fair),
            (Some(Signal::Fair), 28, Signal::Weak),
            (Some(Signal::Fair), 71, Signal::Fair),
            (Some(Signal::Fair), 72, Signal::Good),
            (Some(Signal::Good), 62, Signal::Good),
            (Some(Signal::Good), 61, Signal::Fair),
            (Some(Signal::Weak), 100, Signal::Good),
            (Some(Signal::Good), 0, Signal::Weak),
        ] {
            assert_eq!(
                Signal::follow(shown, strength),
                expected,
                "{shown:?} {strength}"
            );
        }
    }
}
