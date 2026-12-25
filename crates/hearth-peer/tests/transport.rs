//! Devices that connect to each other over the loopback interface.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::SocketAddr;
use std::sync::Arc;

use hearth_peer::{Closing, Guests, SecretKey, Transport, TransportError, Use};

struct End {
    key: SecretKey,
    guests: Arc<Guests>,
    transport: Transport,
}

impl End {
    fn new() -> Self {
        Self::with_key(SecretKey::generate().unwrap())
    }

    fn with_key(key: SecretKey) -> Self {
        let guests = Arc::new(Guests::default());
        let address = "127.0.0.1:0".parse().unwrap();
        let transport = Transport::open_at(&key, guests.clone(), address).unwrap();
        Self {
            key,
            guests,
            transport,
        }
    }

    fn address(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.transport.port().unwrap()))
    }

    fn knows(&self, others: &[&End]) {
        self.guests
            .set(others.iter().map(|other| other.key.public()), []);
    }
}

/// What `from` gets when it connects to `to`.
async fn meet(from: &End, to: &End, purpose: Use) -> Result<(), TransportError> {
    let host = to.transport.clone();
    let accepted = tokio::spawn(async move {
        let arrival = host.next().await.unwrap();
        host.admit(arrival).await
    });
    let connection = from.transport.connect(to.address(), purpose).await?;
    match accepted.await.unwrap() {
        Ok(accepted) => {
            assert_eq!(accepted.peer, from.key.public());
            assert_eq!(connection.peer, to.key.public());
            assert_eq!(accepted.purpose, purpose);
            Ok(())
        }
        // The refusal comes once the handshake is over on this side.
        Err(_) => Err(connection.closed().await),
    }
}

#[tokio::test]
async fn two_devices_that_know_each_other_connect() {
    let (one, other) = (End::new(), End::new());
    one.knows(&[&other]);
    other.knows(&[&one]);
    meet(&one, &other, Use::Exchange).await.unwrap();
    meet(&other, &one, Use::Exchange).await.unwrap();
}

#[tokio::test]
async fn a_device_that_is_not_known_is_refused() {
    let (one, other) = (End::new(), End::new());
    one.knows(&[&other]);
    let error = meet(&one, &other, Use::Exchange).await.unwrap_err();
    assert!(matches!(error, TransportError::Refused), "{error:?}");
    // Nor does this one speak to a device it does not know.
    let error = meet(&other, &one, Use::Exchange).await.unwrap_err();
    assert!(
        matches!(
            error,
            TransportError::Unreachable(_) | TransportError::Refused
        ),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_removed_device_is_told_so() {
    let (one, other) = (End::new(), End::new());
    one.knows(&[&other]);
    other.guests.set([], [one.key.public()]);
    let error = meet(&one, &other, Use::Exchange).await.unwrap_err();
    assert!(matches!(error, TransportError::Removed), "{error:?}");
}

#[tokio::test]
async fn unknown_devices_pair_only_while_both_players_ask() {
    let (one, other) = (End::new(), End::new());
    one.guests.set_pairing(true);
    let error = meet(&one, &other, Use::Pairing).await.unwrap_err();
    assert!(matches!(error, TransportError::Refused), "{error:?}");
    other.guests.set_pairing(true);
    meet(&one, &other, Use::Pairing).await.unwrap();
    // Pairing opens nothing else.
    let error = meet(&one, &other, Use::Exchange).await.unwrap_err();
    assert!(matches!(error, TransportError::Refused), "{error:?}");
}

#[tokio::test]
async fn a_cloned_device_is_refused() {
    let one = End::new();
    let clone = End::with_key(SecretKey::from_pkcs8(one.key.to_pkcs8()).unwrap());
    one.guests.set_pairing(true);
    clone.guests.set_pairing(true);
    let error = meet(&one, &clone, Use::Pairing).await.unwrap_err();
    assert!(matches!(error, TransportError::SameKey), "{error:?}");
}
