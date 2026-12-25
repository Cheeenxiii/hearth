//! Devices that connect to each other over the loopback interface.

use std::net::SocketAddr;
use std::sync::Arc;

use hearth_peer::{Guests, SecretKey, Transport, TransportError, Use};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct End {
    key: SecretKey,
    guests: Arc<Guests>,
    transport: Transport,
}

impl End {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        Self::with_key(SecretKey::generate()?)
    }

    fn with_key(key: SecretKey) -> Result<Self, Box<dyn std::error::Error>> {
        let guests = Arc::new(Guests::default());
        let address = SocketAddr::from(([127, 0, 0, 1], 0));
        let transport = Transport::open_at(&key, guests.clone(), address)?;
        Ok(Self {
            key,
            guests,
            transport,
        })
    }

    fn address(&self) -> Result<SocketAddr, TransportError> {
        Ok(SocketAddr::from(([127, 0, 0, 1], self.transport.port()?)))
    }

    fn knows(&self, others: &[&End]) {
        self.guests
            .set(others.iter().map(|other| other.key.public()), []);
    }
}

/// What `from` gets when it connects to `to`.
async fn meet(from: &End, to: &End, purpose: Use) -> Result<(), TransportError> {
    let accepting = async {
        let arrival = to.transport.next().await;
        let closed = || TransportError::Unreachable("closed".to_owned());
        to.transport.admit(arrival.ok_or_else(closed)?).await
    };
    let (accepted, connection) =
        tokio::join!(accepting, from.transport.connect(to.address()?, purpose));
    let connection = connection?;
    match accepted {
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

/// Why `from` cannot connect to `to`.
async fn refusal(from: &End, to: &End, purpose: Use) -> Result<TransportError, &'static str> {
    meet(from, to, purpose).await.err().ok_or("they connected")
}

#[tokio::test]
async fn two_devices_that_know_each_other_connect() -> TestResult {
    let (one, other) = (End::new()?, End::new()?);
    one.knows(&[&other]);
    other.knows(&[&one]);
    meet(&one, &other, Use::Exchange).await?;
    meet(&other, &one, Use::Exchange).await?;
    Ok(())
}

#[tokio::test]
async fn a_device_that_is_not_known_is_refused() -> TestResult {
    let (one, other) = (End::new()?, End::new()?);
    one.knows(&[&other]);
    let error = refusal(&one, &other, Use::Exchange).await?;
    assert!(matches!(error, TransportError::Refused), "{error:?}");
    // Nor does this one speak to a device it does not know.
    let error = refusal(&other, &one, Use::Exchange).await?;
    assert!(
        matches!(
            error,
            TransportError::Unreachable(_) | TransportError::Refused
        ),
        "{error:?}"
    );
    Ok(())
}

#[tokio::test]
async fn a_removed_device_is_told_so() -> TestResult {
    let (one, other) = (End::new()?, End::new()?);
    one.knows(&[&other]);
    other.guests.set([], [one.key.public()]);
    let error = refusal(&one, &other, Use::Exchange).await?;
    assert!(matches!(error, TransportError::Removed), "{error:?}");
    Ok(())
}

#[tokio::test]
async fn unknown_devices_pair_only_while_both_players_ask() -> TestResult {
    let (one, other) = (End::new()?, End::new()?);
    one.guests.set_pairing(true);
    let error = refusal(&one, &other, Use::Pairing).await?;
    assert!(matches!(error, TransportError::Refused), "{error:?}");
    other.guests.set_pairing(true);
    meet(&one, &other, Use::Pairing).await?;
    // Pairing opens nothing else.
    let error = refusal(&one, &other, Use::Exchange).await?;
    assert!(matches!(error, TransportError::Refused), "{error:?}");
    Ok(())
}

#[tokio::test]
async fn a_cloned_device_is_refused() -> TestResult {
    let one = End::new()?;
    let clone = End::with_key(SecretKey::from_pkcs8(one.key.to_pkcs8())?)?;
    one.guests.set_pairing(true);
    clone.guests.set_pairing(true);
    let error = refusal(&one, &clone, Use::Pairing).await?;
    assert!(matches!(error, TransportError::SameKey), "{error:?}");
    Ok(())
}
