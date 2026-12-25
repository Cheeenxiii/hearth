//! The keys of a device, and what they sign.

use std::fmt;
use std::str::FromStr;

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair as _, UnparsedPublicKey};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// The bytes of a value of `N` bytes written in lowercase hexadecimal digits.
fn from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digits = text.as_bytes();
    if digits.len() != 2 * N {
        return None;
    }
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let mut bytes = [0; N];
    for (byte, pair) in bytes.iter_mut().zip(digits.as_chunks::<2>().0) {
        *byte = digit(pair[0])? << 4 | digit(pair[1])?;
    }
    Some(bytes)
}

/// A type of `$length` bytes, written in hexadecimal digits.
macro_rules! bytes_in_hex {
    ($(#[$doc:meta])* $name:ident, $length:literal, $what:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name([u8; $length]);

        impl $name {
            pub const fn from_bytes(bytes: [u8; $length]) -> Self {
                Self(bytes)
            }

            pub const fn as_bytes(&self) -> &[u8; $length] {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({self})", stringify!($name))
            }
        }

        impl FromStr for $name {
            type Err = InvalidHex;

            fn from_str(text: &str) -> Result<Self, InvalidHex> {
                from_hex(text).map(Self).ok_or(InvalidHex($what))
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                String::deserialize(deserializer)?.parse().map_err(de::Error::custom)
            }
        }
    };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("not {0} in lowercase hexadecimal digits")]
pub struct InvalidHex(&'static str);

bytes_in_hex! {
    /// The public half of an Ed25519 key.
    PublicKey, 32, "a public key"
}

bytes_in_hex! {
    /// An Ed25519 signature.
    Signature, 64, "a signature"
}

impl PublicKey {
    /// Whether the holder of this key signed `message` for the use `context`.
    pub fn verifies(&self, context: &str, message: &[u8], signature: &Signature) -> bool {
        UnparsedPublicKey::new(&ED25519, self.0)
            .verify(&signed_bytes(context, message), &signature.0)
            .is_ok()
    }
}

/// What is signed: a signature given for one use says nothing for another.
fn signed_bytes(context: &str, message: &[u8]) -> Vec<u8> {
    [b"hearth-peer 1 ", context.as_bytes(), b"\n", message].concat()
}

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error("the system gives no random bytes")]
    NoRandomness,
    #[error("not a private key")]
    Invalid,
}

/// The private half of an Ed25519 key.
pub struct SecretKey {
    pair: Ed25519KeyPair,
    pkcs8: Vec<u8>,
}

impl SecretKey {
    pub fn generate() -> Result<Self, KeyError> {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| KeyError::NoRandomness)?;
        Self::from_pkcs8(pkcs8.as_ref())
    }

    pub fn from_pkcs8(pkcs8: &[u8]) -> Result<Self, KeyError> {
        Ok(Self {
            pair: Ed25519KeyPair::from_pkcs8(pkcs8).map_err(|_| KeyError::Invalid)?,
            pkcs8: pkcs8.to_owned(),
        })
    }

    /// The key as it is stored, in PKCS #8.
    pub fn to_pkcs8(&self) -> &[u8] {
        &self.pkcs8
    }

    pub fn public(&self) -> PublicKey {
        let mut key = [0; 32];
        key.copy_from_slice(self.pair.public_key().as_ref());
        PublicKey(key)
    }

    /// Signs `message` for the use `context`.
    pub fn sign(&self, context: &str, message: &[u8]) -> Signature {
        let mut signature = [0; 64];
        signature.copy_from_slice(self.pair.sign(&signed_bytes(context, message)).as_ref());
        Signature(signature)
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecretKey of {:?}", self.public())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_signature_holds_for_its_message_and_its_use_alone() -> TestResult {
        let key = SecretKey::generate()?;
        let signature = key.sign("entry", b"message");
        assert!(key.public().verifies("entry", b"message", &signature));
        assert!(!key.public().verifies("removal", b"message", &signature));
        assert!(!key.public().verifies("entry", b"other", &signature));
        let other = SecretKey::generate()?.public();
        assert!(!other.verifies("entry", b"message", &signature));
        Ok(())
    }

    #[test]
    fn a_key_is_the_same_once_stored() -> TestResult {
        let key = SecretKey::generate()?;
        let read = SecretKey::from_pkcs8(key.to_pkcs8())?;
        assert_eq!(read.public(), key.public());
        assert!(SecretKey::from_pkcs8(b"nothing").is_err());
        Ok(())
    }

    #[test]
    fn a_key_has_one_written_form() -> TestResult {
        let text = SecretKey::generate()?.public().to_string();
        assert_eq!(text.parse::<PublicKey>()?.to_string(), text);
        for wrong in [&text.to_uppercase(), &text[1..], &format!("{text}0"), "é"] {
            assert!(wrong.parse::<PublicKey>().is_err() || *wrong == text);
        }
        Ok(())
    }
}
