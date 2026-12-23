//! NetworkManager's connection profiles: the few settings Hearth writes and reads.

use std::collections::HashMap;
use std::fmt;

use zbus::{OwnedVariant, Variant};

use super::state::{NetworkId, Passphrase, Security, Ssid};

type Section = HashMap<&'static str, Variant<'static>>;

/// Settings to write, by section and key. They may hold a password, so they are never printed.
pub struct Settings(pub HashMap<&'static str, Section>);

impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Settings(redacted)")
    }
}

/// Settings as NetworkManager gives them, without the secrets.
pub type ReadSettings = HashMap<String, HashMap<String, OwnedVariant>>;

pub const CONNECTION: &str = "connection";
/// Whether NetworkManager connects by itself; on unless set.
pub const AUTOCONNECT: &str = "autoconnect";
const WIFI: &str = "802-11-wireless";
const WIFI_SECURITY: &str = "802-11-wireless-security";
const WIRED: &str = "802-3-ethernet";
/// The kinds of `key-mgmt` for a password. The first one, despite its name, takes WPA3 too.
const WPA2_OR_WPA3: &str = "wpa-psk";
const WPA3: &str = "sae";
/// The longest wait for an address, in seconds.
const ADDRESS_TIMEOUT: i32 = 20;
/// The identity of the one wired profile, Hearth's, which the image brings.
pub const WIRED_UUID: &str = "6d1a3c5e-8f0b-4e57-9d3c-2b7f4a90e618";

/// What a profile is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purpose {
    Wifi {
        network: NetworkId,
        /// When it last worked, in seconds since the epoch.
        last_used: u64,
        autoconnect: bool,
        /// The network is looked for by name.
        hidden: bool,
        /// Only WPA3 will do.
        wpa3: bool,
    },
    /// Hearth's wired profile.
    Wired,
    Other,
}

impl Purpose {
    pub fn of(settings: &ReadSettings) -> Purpose {
        let text = |section: &str, key: &str| {
            let value = settings.get(section)?.get(key)?;
            <&str>::try_from(value).ok()
        };
        match text(CONNECTION, "type") {
            Some(WIRED) if text(CONNECTION, "uuid") == Some(WIRED_UUID) => return Purpose::Wired,
            Some(WIFI) => {}
            _ => return Purpose::Other,
        }
        if text(WIFI, "mode").is_some_and(|mode| mode != "infrastructure") {
            return Purpose::Other;
        }
        let value = |section: &str, key: &str| settings.get(section)?.get(key).cloned();
        let ssid = value(WIFI, "ssid")
            .and_then(|ssid| Vec::<u8>::try_from(ssid).ok())
            .and_then(|ssid| Ssid::new(ssid).ok());
        let Some(ssid) = ssid else {
            return Purpose::Other;
        };
        let security = if settings.contains_key(WIFI_SECURITY) {
            match text(WIFI_SECURITY, "key-mgmt") {
                Some(WPA2_OR_WPA3 | WPA3) => Security::Passphrase,
                Some("owe") => Security::Open,
                Some("wpa-eap" | "wpa-eap-suite-b-192") => Security::Enterprise,
                _ => Security::Outdated,
            }
        } else {
            Security::Open
        };
        let last_used = value(CONNECTION, "timestamp")
            .and_then(|timestamp| u64::try_from(timestamp).ok())
            .unwrap_or_default();
        let flag = |section: &str, key: &str| value(section, key).and_then(|it| it.try_into().ok());
        Purpose::Wifi {
            network: NetworkId { ssid, security },
            last_used,
            autoconnect: flag(CONNECTION, AUTOCONNECT).unwrap_or(true),
            hidden: flag(WIFI, "hidden").unwrap_or(false),
            wpa3: text(WIFI_SECURITY, "key-mgmt") == Some(WPA3),
        }
    }
}

/// The profile of a network to join. With `wpa3`, it never connects through WPA2. In range,
/// NetworkManager completes the profile from the access point. Otherwise the profile says it
/// all, and the network is looked for by name, as a `hidden` one always is. NetworkManager names
/// the profile after the network.
///
/// One kind of address is enough (`may-fail`, which is the default).
pub fn wifi(
    ssid: &Ssid,
    passphrase: Option<&Passphrase>,
    in_range: bool,
    hidden: bool,
    wpa3: bool,
) -> Settings {
    let mut wireless = HashMap::from([("ssid", Variant::from(ssid.as_bytes().to_vec()))]);
    if hidden || !in_range {
        wireless.insert("hidden", true.into());
    }
    let address = || {
        HashMap::from([
            ("method", Variant::from("auto")),
            ("dhcp-timeout", ADDRESS_TIMEOUT.into()),
        ])
    };
    let mut ipv6 = address();
    ipv6.insert("ra-timeout", ADDRESS_TIMEOUT.into());
    let mut settings = HashMap::from([
        (CONNECTION, HashMap::from([("type", WIFI.into())])),
        (WIFI, wireless),
        ("ipv4", address()),
        ("ipv6", ipv6),
    ]);
    if let Some(passphrase) = passphrase {
        let mut security = HashMap::from([("psk", Variant::from(passphrase.as_str().to_owned()))]);
        if wpa3 {
            security.insert("key-mgmt", WPA3.into());
        } else if !in_range {
            security.insert("key-mgmt", WPA2_OR_WPA3.into());
        }
        settings.insert(WIFI_SECURITY, security);
    }
    Settings(settings)
}

/// Hearth's wired profile: any port, connected as soon as a cable is.
pub fn wired() -> Settings {
    Settings(HashMap::from([
        (
            CONNECTION,
            HashMap::from([
                ("type", WIRED.into()),
                ("id", "Wired".into()),
                ("uuid", WIRED_UUID.into()),
            ]),
        ),
        (WIRED, HashMap::new()),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_image_brings_the_wired_profile() {
        let profile = include_str!(
            "../../../../image/mkosi.extra/usr/lib/NetworkManager/system-connections/hearth-wired.nmconnection"
        );
        let has = |line: &str| profile.lines().any(|it| it == line);
        assert!(has(&format!("uuid={WIRED_UUID}")));
        assert!(has("type=ethernet"));
    }
}
