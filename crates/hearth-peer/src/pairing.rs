//! Two devices that meet: six digits that both show, and that the player compares.
//!
//! The connection is encrypted but proves nothing yet: each end only knows that the other
//! holds the transport key it presents. The digits come from the keys of both and from a
//! random value of each. The device that asked commits to its own before it learns the
//! other's, as in Bluetooth's numeric comparison, so a machine in the middle has one chance
//! in a million, and cannot look for keys that give the same digits on both screens.
//!
//! ```text
//! asking                                  asked
//! Hello { identity, .., commitment }  →
//!                                     ←  Hello { identity, .., random }
//! Random { random }                   →
//!            both show the digits, the player confirms on both
//! ```

use std::fmt;

use aws_lc_rs::rand::{SecureRandom as _, SystemRandom};
use hearth_save::Digest;
use serde::{Deserialize, Serialize};

use crate::devices::DeviceKind;
use crate::key::{KeyError, PublicKey, SecretKey, Signature};

const PROOF: &str = "transport";

/// Who a device says it is, with the proof that its two keys belong together.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Introduction {
    pub key: PublicKey,
    /// The transport key, signed by `key`.
    pub proof: Signature,
    /// What it says it is. It only words the question: the player decides.
    pub kind: DeviceKind,
    pub name: String,
}

impl Introduction {
    /// The introduction of the device that holds `key`, whose connections prove `transport`.
    pub fn new(key: &SecretKey, transport: &PublicKey, kind: DeviceKind, name: &str) -> Self {
        Self {
            key: key.public(),
            proof: key.sign(PROOF, transport.as_bytes()),
            kind,
            name: name.to_owned(),
        }
    }

    /// Whether the device that proved `transport` holds the key it names.
    pub fn is_proven(&self, transport: &PublicKey) -> bool {
        self.key != *transport && self.key.verifies(PROOF, transport.as_bytes(), &self.proof)
    }
}

/// The random value of one end.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Random(pub(crate) Digest);

impl Random {
    pub fn generate() -> Result<Self, KeyError> {
        let mut bytes = [0; 32];
        SystemRandom::new()
            .fill(&mut bytes)
            .map_err(|_| KeyError::NoRandomness)?;
        Ok(Self(Digest::from_bytes(bytes)))
    }

    /// What the device that asks says of its value before it learns the other's.
    pub fn commitment(&self, asking: &Side) -> Digest {
        digest("commitment", &[&asking.key, &asking.transport], &[&self.0])
    }
}

/// The two keys of one end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Side {
    pub key: PublicKey,
    pub transport: PublicKey,
}

/// The six digits that both devices show.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Digits(u32);

impl Digits {
    pub fn new(asking: (&Side, &Random), asked: (&Side, &Random)) -> Self {
        let digest = digest(
            "digits",
            &[
                &asking.0.key,
                &asking.0.transport,
                &asked.0.key,
                &asked.0.transport,
            ],
            &[&asking.1.0, &asked.1.0],
        );
        let [a, b, c, d, e, f, g, h, ..] = *digest.as_bytes();
        // Of 64 bits, the remainder is even enough for a million values.
        let number = u64::from_be_bytes([a, b, c, d, e, f, g, h]) % 1_000_000;
        Self(number as u32)
    }
}

impl fmt::Display for Digits {
    /// All six, those that begin with a zero included.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:06}", self.0)
    }
}

/// The SHA-256 of values of a fixed size, for one use.
fn digest(context: &str, keys: &[&PublicKey], values: &[&Digest]) -> Digest {
    let mut text = format!("hearth-peer 1 pairing {context}\n").into_bytes();
    for key in keys {
        text.extend_from_slice(key.as_bytes());
    }
    for value in values {
        text.extend_from_slice(value.as_bytes());
    }
    Digest::of(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn side() -> Result<Side, KeyError> {
        Ok(Side {
            key: SecretKey::generate()?.public(),
            transport: SecretKey::generate()?.public(),
        })
    }

    #[test]
    fn the_digits_depend_on_every_key_and_value() -> TestResult {
        let (asking, asked) = (side()?, side()?);
        let (a, b) = (Random::generate()?, Random::generate()?);
        let digits = Digits::new((&asking, &a), (&asked, &b));
        assert_eq!(digits, Digits::new((&asking, &a), (&asked, &b)));
        assert_eq!(digits.to_string().len(), 6);
        // One of these could give the same digits, once in a million; all of them, never.
        let others = [
            Digits::new((&asked, &a), (&asking, &b)),
            Digits::new((&asking, &b), (&asked, &a)),
            Digits::new((&side()?, &a), (&asked, &b)),
            Digits::new((&asking, &a), (&side()?, &b)),
        ];
        assert!(others.iter().filter(|other| **other == digits).count() < 2);
        Ok(())
    }

    #[test]
    fn a_commitment_binds_the_value_and_who_made_it() -> TestResult {
        let asking = side()?;
        let random = Random::generate()?;
        let commitment = random.commitment(&asking);
        assert_eq!(random.commitment(&asking), commitment);
        assert_ne!(random.commitment(&side()?), commitment);
        assert_ne!(Random::generate()?.commitment(&asking), commitment);
        Ok(())
    }

    #[test]
    fn an_introduction_proves_its_own_transport_key_alone() -> TestResult {
        let key = SecretKey::generate()?;
        let transport = SecretKey::generate()?.public();
        let introduction = Introduction::new(&key, &transport, DeviceKind::Console, "Console");
        assert!(introduction.is_proven(&transport));
        assert!(!introduction.is_proven(&SecretKey::generate()?.public()));
        let stolen = Introduction {
            key: SecretKey::generate()?.public(),
            ..introduction
        };
        assert!(!stolen.is_proven(&transport));
        Ok(())
    }
}
