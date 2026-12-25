//! Who the two ends are: a certificate each, which the other one knows by its fingerprint.

use std::fmt;

use p256::ecdsa::SigningKey;
use p256::pkcs8::DecodePrivateKey;
use str0m::config::DtlsCert;
use str0m::crypto::{self, from_feature_flags};

use crate::{Error, Result};

/// The SHA-256 of a certificate, which the pairing keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fingerprint(pub [u8; 32]);

impl Fingerprint {
    pub(crate) fn to_library(self) -> crypto::Fingerprint {
        crypto::Fingerprint {
            hash_func: "sha-256".to_owned(),
            bytes: self.0.to_vec(),
        }
    }
}

/// The certificate of this console and its key.
#[derive(Clone)]
pub struct Identity {
    certificate: DtlsCert,
    fingerprint: Fingerprint,
}

impl Identity {
    /// Takes a certificate in DER, and its key: one of P-256 in PKCS#8, also in DER.
    pub fn new(certificate: Vec<u8>, key: Vec<u8>) -> Result<Self> {
        // The library takes a key that it cannot read for a mistake of the program.
        SigningKey::from_pkcs8_der(&key).map_err(|_| Error::Key)?;
        let fingerprint = Fingerprint(from_feature_flags().sha256_provider.sha256(&certificate));
        Ok(Self {
            certificate: DtlsCert {
                certificate,
                private_key: key,
            },
            fingerprint,
        })
    }

    /// What the other end has to know of this one.
    pub fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }

    pub(crate) fn certificate(&self) -> DtlsCert {
        self.certificate.clone()
    }
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity")
            .field("fingerprint", &self.fingerprint)
            .finish_non_exhaustive()
    }
}
