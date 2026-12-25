//! Connections between devices: QUIC, with TLS 1.3 and the raw public keys of both ends
//! (RFC 7250). No certificate, authority, name or account takes part.
//!
//! A connection is for one of two uses, which the ends agree on in the handshake:
//! - [`Use::Exchange`] is refused to any key that is not of the home or of a friend's console;
//! - [`Use::Pairing`] takes unknown keys, only while the player adds a device.
//!
//! Nothing that a refused device sends is read. A device that was removed is told so by the
//! way its connection is closed.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use quinn::crypto::rustls::{HandshakeData, QuicClientConfig, QuicServerConfig};
use quinn::{ConnectionError, Endpoint, EndpointConfig, IdleTimeout, TransportConfig, VarInt};
use rustls::client::AlwaysResolvesClientRawPublicKeys;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls13_signature_with_raw_key};
use rustls::pki_types::{
    CertificateDer, PrivatePkcs8KeyDer, ServerName, SubjectPublicKeyInfoDer, UnixTime,
};
use rustls::server::AlwaysResolvesServerRawPublicKeys;
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::sign::CertifiedKey;
use rustls::{
    CertificateError, DigitallySignedStruct, DistinguishedName, Error as TlsError, SignatureScheme,
};

use crate::address::is_of_the_home;
use crate::key::{PublicKey, SecretKey};

/// The port of a device, unless another program has it.
pub const PORT: u16 = 43270;

/// How long a device that says nothing counts as there.
const SILENCE: Duration = Duration::from_secs(15);
const KEEP_ALIVE: Duration = Duration::from_secs(5);

/// Requests that the other end may have open at once.
const REQUESTS_AT_ONCE: u32 = 16;

/// What comes before the 32 bytes of an Ed25519 key in its SubjectPublicKeyInfo (RFC 8410).
const SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

/// What a connection is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Use {
    Exchange,
    Pairing,
}

impl Use {
    const ALL: [Self; 2] = [Self::Exchange, Self::Pairing];

    /// The name in the handshake. A version that the other end could not read takes a new one.
    fn protocol(self) -> &'static [u8] {
        match self {
            Self::Exchange => b"hearth/1",
            Self::Pairing => b"hearth-pairing/1",
        }
    }
}

/// How this device regards the one that holds a transport key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Standing {
    /// Of the home, or a friend's console.
    Known,
    Removed,
    Unknown,
}

/// Whom this device speaks to at present.
pub trait Access: Send + Sync + 'static {
    fn standing(&self, transport: &PublicKey) -> Standing;
    /// Whether the player is adding a device.
    fn is_pairing(&self) -> bool;
}

/// Why a connection was closed, as its code says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Closing {
    Done = 0,
    /// Not of the home, or no device is being added.
    Refused = 1,
    /// Of the home once, and removed.
    Removed = 2,
    /// It said what no device of this version says.
    Misbehaved = 3,
}

#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    #[error("the network cannot be opened: {0}")]
    Io(#[from] std::io::Error),
    #[error("the keys cannot be used: {0}")]
    Tls(#[from] TlsError),
    #[error("not an address of the home's network")]
    OutsideTheHome,
    #[error("the other device refuses this one")]
    Refused,
    #[error("the other device removed this one")]
    Removed,
    #[error("the other device has the key of this one")]
    SameKey,
    #[error("no answer: {0}")]
    Unreachable(String),
}

impl From<ConnectionError> for TransportError {
    fn from(error: ConnectionError) -> Self {
        let code = match &error {
            ConnectionError::ApplicationClosed(closed) => closed.error_code,
            // A key refused in the handshake.
            ConnectionError::ConnectionClosed(closed)
                if closed.error_code.to_string().contains("crypto") =>
            {
                return Self::Refused;
            }
            _ => return Self::Unreachable(error.to_string()),
        };
        match code.into_inner() {
            1 => Self::Refused,
            2 => Self::Removed,
            _ => Self::Unreachable(error.to_string()),
        }
    }
}

/// A connection whose other end proved its transport key.
#[derive(Clone, Debug)]
pub struct Connection {
    pub peer: PublicKey,
    pub purpose: Use,
    connection: quinn::Connection,
}

impl Connection {
    pub fn address(&self) -> SocketAddr {
        self.connection.remote_address()
    }

    pub fn close(&self, closing: Closing) {
        self.connection.close(VarInt::from_u32(closing as u32), b"");
    }

    /// Waits until the connection is over.
    pub async fn closed(&self) -> TransportError {
        self.connection.closed().await.into()
    }

    pub fn is_closed(&self) -> bool {
        self.connection.close_reason().is_some()
    }

    /// Waits until what was sent has arrived. An end that is said while the network is full of
    /// other data is not sent, and the other device would wait for it until its patience ends.
    pub(crate) async fn drain(&self) {
        if let Ok((mut last, _)) = self.connection.open_bi().await
            && last.finish().is_ok()
        {
            let _is_received = last.stopped().await;
        }
    }

    /// Whether the other end closed it because it pairs with no device now.
    pub(crate) fn is_refused(&self) -> bool {
        let reason = self.connection.close_reason();
        reason.is_some_and(|reason| matches!(reason.into(), TransportError::Refused))
    }

    pub(crate) fn streams(&self) -> &quinn::Connection {
        &self.connection
    }
}

/// A device that asks to connect, of which nothing is known yet.
pub struct Arrival(quinn::Incoming);

/// The end of this device on the network.
#[derive(Clone)]
pub struct Transport {
    endpoint: Endpoint,
    own: PublicKey,
    access: Arc<dyn Access>,
    exchange: quinn::ClientConfig,
    pairing: quinn::ClientConfig,
}

impl Transport {
    /// Listens on [`PORT`], or on any other if it is taken, on every address of the machine.
    pub fn open(key: &SecretKey, access: Arc<dyn Access>) -> Result<Self, TransportError> {
        Self::open_at(key, access, SocketAddr::new(IpAddr::from([0u16; 8]), PORT))
    }

    /// Listens at `address`, or on any other port if that one is taken.
    pub fn open_at(
        key: &SecretKey,
        access: Arc<dyn Access>,
        address: SocketAddr,
    ) -> Result<Self, TransportError> {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let held = Arc::new(certified(key, &provider)?);
        let server = server_config(&provider, &held, &access)?;
        let socket = bind(address).or_else(|_| bind(SocketAddr::new(address.ip(), 0)))?;
        let endpoint = Endpoint::new(
            EndpointConfig::default(),
            Some(server),
            socket,
            Arc::new(quinn::TokioRuntime),
        )?;
        Ok(Self {
            endpoint,
            own: key.public(),
            exchange: client_config(&provider, &held, Use::Exchange, &access)?,
            pairing: client_config(&provider, &held, Use::Pairing, &access)?,
            access,
        })
    }

    /// The port on which it listens.
    pub fn port(&self) -> Result<u16, TransportError> {
        Ok(self.endpoint.local_addr()?.port())
    }

    /// Connects to the device at `address`.
    pub async fn connect(
        &self,
        address: SocketAddr,
        purpose: Use,
    ) -> Result<Connection, TransportError> {
        if !is_of_the_home(address.ip()) {
            return Err(TransportError::OutsideTheHome);
        }
        let config = match purpose {
            Use::Exchange => &self.exchange,
            Use::Pairing => &self.pairing,
        };
        // The name is a formality of TLS: keys alone say who answers.
        let connection = self
            .endpoint
            .connect_with(config.clone(), mapped(address, &self.endpoint)?, "hearth")
            .map_err(|error| TransportError::Unreachable(error.to_string()))?
            .await?;
        self.admitted(connection)
    }

    /// The next device that asks to connect; `None` once the transport is closed. A call that
    /// is given up loses none of them.
    pub async fn next(&self) -> Option<Arrival> {
        loop {
            let incoming = self.endpoint.accept().await?;
            if !is_of_the_home(incoming.remote_address().ip()) {
                incoming.ignore();
            } else if incoming.remote_address_validated() || !incoming.may_retry() {
                return Some(Arrival(incoming));
            } else if let Err(error) = incoming.retry() {
                // Asked for, so that a forged address makes this device do no handshake.
                tracing::debug!(%error, "cannot ask a device to prove its address");
            }
        }
    }

    /// Lets in a device that asked, if it may.
    pub async fn admit(&self, arrival: Arrival) -> Result<Connection, TransportError> {
        self.admitted(arrival.0.await?)
    }

    /// Ends every connection and stops listening, and waits until the others were told.
    pub async fn close(&self) {
        self.hang_up();
        self.endpoint.wait_idle().await;
    }

    pub(crate) fn hang_up(&self) {
        self.endpoint
            .close(VarInt::from_u32(Closing::Done as u32), b"");
    }

    fn admitted(&self, connection: quinn::Connection) -> Result<Connection, TransportError> {
        let refuse = |closing: Closing, error| {
            connection.close(VarInt::from_u32(closing as u32), b"");
            Err(error)
        };
        let (Some(peer), Some(purpose)) = (peer_key(&connection), purpose(&connection)) else {
            return refuse(Closing::Refused, TransportError::Refused);
        };
        if peer == self.own {
            return refuse(Closing::Refused, TransportError::SameKey);
        }
        match (purpose, self.access.standing(&peer)) {
            (Use::Exchange, Standing::Known) => {}
            (Use::Exchange, Standing::Removed) => {
                return refuse(Closing::Removed, TransportError::Refused);
            }
            (Use::Pairing, _) if self.access.is_pairing() => {}
            _ => return refuse(Closing::Refused, TransportError::Refused),
        }
        Ok(Connection {
            peer,
            purpose,
            connection,
        })
    }
}

fn bind(address: SocketAddr) -> std::io::Result<std::net::UdpSocket> {
    std::net::UdpSocket::bind(address)
}

/// `address` as the socket of `endpoint` takes it: one of IPv6 wants IPv4 addresses mapped.
fn mapped(address: SocketAddr, endpoint: &Endpoint) -> Result<SocketAddr, TransportError> {
    Ok(match (address, endpoint.local_addr()?) {
        (SocketAddr::V4(v4), SocketAddr::V6(_)) => {
            SocketAddr::new(v4.ip().to_ipv6_mapped().into(), v4.port())
        }
        (address, _) => address,
    })
}

fn purpose(connection: &quinn::Connection) -> Option<Use> {
    let data = connection
        .handshake_data()?
        .downcast::<HandshakeData>()
        .ok()?;
    let protocol = data.protocol?;
    Use::ALL
        .into_iter()
        .find(|purpose| purpose.protocol() == protocol)
}

fn peer_key(connection: &quinn::Connection) -> Option<PublicKey> {
    let presented = connection
        .peer_identity()?
        .downcast::<Vec<CertificateDer<'static>>>()
        .ok()?;
    match presented.as_slice() {
        [only] => key_of(only),
        _ => None,
    }
}

/// The key in the SubjectPublicKeyInfo that stands for a certificate.
fn key_of(presented: &CertificateDer<'_>) -> Option<PublicKey> {
    let key = presented.as_ref().strip_prefix(&SPKI_PREFIX)?;
    Some(PublicKey::from_bytes(key.try_into().ok()?))
}

fn certified(key: &SecretKey, provider: &CryptoProvider) -> Result<CertifiedKey, TlsError> {
    let signing = provider
        .key_provider
        .load_private_key(PrivatePkcs8KeyDer::from(key.to_pkcs8().to_vec()).into())?;
    let presented = [&SPKI_PREFIX[..], key.public().as_bytes()].concat();
    Ok(CertifiedKey::new(
        vec![CertificateDer::from(presented)],
        signing,
    ))
}

fn server_config(
    provider: &Arc<CryptoProvider>,
    held: &Arc<CertifiedKey>,
    access: &Arc<dyn Access>,
) -> Result<quinn::ServerConfig, TransportError> {
    let mut tls = rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(Arc::new(Verifier::new(provider, access)))
        .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(
            held.clone(),
        )));
    tls.alpn_protocols = Use::ALL.map(|purpose| purpose.protocol().to_vec()).into();
    // A resumed session would keep the standing that a device had when it began.
    tls.send_tls13_tickets = 0;
    tls.max_early_data_size = 0;
    let crypto =
        QuicServerConfig::try_from(tls).map_err(|error| TlsError::General(error.to_string()))?;
    let mut config = quinn::ServerConfig::with_crypto(Arc::new(crypto));
    config.transport_config(transport_config()?);
    Ok(config)
}

fn client_config(
    provider: &Arc<CryptoProvider>,
    held: &Arc<CertifiedKey>,
    purpose: Use,
    access: &Arc<dyn Access>,
) -> Result<quinn::ClientConfig, TransportError> {
    let mut tls = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Verifier::new(provider, access)))
        .with_client_cert_resolver(Arc::new(AlwaysResolvesClientRawPublicKeys::new(
            held.clone(),
        )));
    tls.alpn_protocols = vec![purpose.protocol().to_vec()];
    tls.resumption = rustls::client::Resumption::disabled();
    let crypto =
        QuicClientConfig::try_from(tls).map_err(|error| TlsError::General(error.to_string()))?;
    let mut config = quinn::ClientConfig::new(Arc::new(crypto));
    config.transport_config(transport_config()?);
    Ok(config)
}

fn transport_config() -> Result<Arc<TransportConfig>, TransportError> {
    let silence = IdleTimeout::try_from(SILENCE)
        .map_err(|error| TransportError::Unreachable(error.to_string()))?;
    let mut config = TransportConfig::default();
    config
        .max_idle_timeout(Some(silence))
        .keep_alive_interval(Some(KEEP_ALIVE))
        .max_concurrent_bidi_streams(VarInt::from_u32(REQUESTS_AT_ONCE))
        .max_concurrent_uni_streams(VarInt::from_u32(0));
    Ok(Arc::new(config))
}

/// Checks that the other end holds the key it presents, and turns away those that this
/// device does not speak to. The use of the connection is settled just after.
#[derive(Clone)]
struct Verifier {
    provider: Arc<CryptoProvider>,
    access: Arc<dyn Access>,
}

impl std::fmt::Debug for Verifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Verifier")
    }
}

impl Verifier {
    fn new(provider: &Arc<CryptoProvider>, access: &Arc<dyn Access>) -> Self {
        Self {
            provider: provider.clone(),
            access: access.clone(),
        }
    }

    fn check(&self, presented: &CertificateDer<'_>) -> Result<(), TlsError> {
        let key = key_of(presented).ok_or(CertificateError::BadEncoding)?;
        match self.access.standing(&key) {
            Standing::Known | Standing::Removed => Ok(()),
            Standing::Unknown if self.access.is_pairing() => Ok(()),
            Standing::Unknown => Err(CertificateError::ApplicationVerificationFailure.into()),
        }
    }

    fn check_signature(
        &self,
        message: &[u8],
        presented: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature_with_raw_key(
            message,
            &SubjectPublicKeyInfoDer::from(presented.as_ref()),
            signature,
            &self.provider.signature_verification_algorithms,
        )
    }
}

fn no_tls12() -> TlsError {
    TlsError::PeerIncompatible(rustls::PeerIncompatible::Tls13RequiredForQuic)
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        self.check(end_entity)
            .map(|()| ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Err(no_tls12())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        self.check_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

impl ClientCertVerifier for Verifier {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, TlsError> {
        self.check(end_entity)
            .map(|()| ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Err(no_tls12())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        self.check_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

/// The access of a device whose lists change while it runs.
#[derive(Default)]
pub struct Guests {
    state: RwLock<GuestsState>,
}

#[derive(Default)]
struct GuestsState {
    known: std::collections::BTreeSet<PublicKey>,
    removed: std::collections::BTreeSet<PublicKey>,
    is_pairing: bool,
}

impl Guests {
    /// Replaces the transport keys of those this device speaks to, and of those it no longer
    /// does.
    pub fn set(
        &self,
        known: impl IntoIterator<Item = PublicKey>,
        removed: impl IntoIterator<Item = PublicKey>,
    ) {
        let mut state = self.state.write().unwrap_or_else(PoisonError::into_inner);
        state.known = known.into_iter().collect();
        state.removed = removed.into_iter().collect();
    }

    pub fn set_pairing(&self, is_pairing: bool) {
        self.state
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .is_pairing = is_pairing;
    }
}

impl Access for Guests {
    fn standing(&self, transport: &PublicKey) -> Standing {
        let state = self.state.read().unwrap_or_else(PoisonError::into_inner);
        if state.removed.contains(transport) {
            Standing::Removed
        } else if state.known.contains(transport) {
            Standing::Known
        } else {
            Standing::Unknown
        }
    }

    fn is_pairing(&self) -> bool {
        self.state
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_pairing
    }
}
