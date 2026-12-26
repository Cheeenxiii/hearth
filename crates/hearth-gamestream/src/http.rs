//! The requests to a computer, over HTTP before it is paired and HTTPS after.

use std::net::SocketAddr;
use std::time::Duration;

use curl::easy::Easy;

use crate::{Error, Result};

/// Longest time for a connection on the home network.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// `CURLE_SSL_PINNEDPUBKEYNOTMATCH`: the certificate has another key than the one asked for.
const OTHER_KEY: u32 = 90;

/// What an encrypted request needs: who asks, and who has to answer.
#[derive(Clone, Copy)]
pub struct Credentials<'a> {
    /// The console's certificate for this computer, in PEM.
    pub certificate: &'a str,
    /// Its private key, in PEM.
    pub key: &'a str,
    /// The public key that the computer must have, as curl writes it.
    pub host_key: &'a str,
}

pub struct Request<'a> {
    pub address: SocketAddr,
    /// Starts with `/`.
    pub path: &'a str,
    /// Encoded, without `?`.
    pub query: &'a str,
    /// `None` for a request in clear.
    pub credentials: Option<Credentials<'a>>,
    /// For the whole request.
    pub timeout: Duration,
    /// Most bytes that the answer may have.
    pub limit: usize,
}

impl Request<'_> {
    fn url(&self) -> String {
        let scheme = if self.credentials.is_some() {
            "https"
        } else {
            "http"
        };
        let Self {
            address,
            path,
            query,
            ..
        } = self;
        format!("{scheme}://{address}{path}?{query}")
    }

    /// The body of the answer. The protocol has a status of its own in most of them, beside
    /// the one of HTTP that is checked here.
    pub fn send(&self) -> Result<Vec<u8>> {
        let mut easy = Easy::new();
        easy.url(&self.url())?;
        // A computer of the home network is never behind a proxy.
        easy.noproxy("*")?;
        easy.connect_timeout(CONNECT_TIMEOUT)?;
        easy.timeout(self.timeout)?;
        if let Some(credentials) = self.credentials {
            // The certificate of the computer is its own work, so that no authority vouches
            // for it: its key alone tells who it is. curl checks it whatever these two say.
            easy.ssl_verify_peer(false)?;
            easy.ssl_verify_host(false)?;
            easy.pinned_public_key(credentials.host_key)?;
            easy.ssl_cert_type("PEM")?;
            easy.ssl_cert_blob(credentials.certificate.as_bytes())?;
            easy.ssl_key_type("PEM")?;
            easy.ssl_key_blob(credentials.key.as_bytes())?;
        }
        let mut body = Vec::new();
        let mut too_long = false;
        let sent = {
            let mut transfer = easy.transfer();
            transfer.write_function(|data| {
                too_long = body.len() + data.len() > self.limit;
                if too_long {
                    return Ok(0);
                }
                body.extend_from_slice(data);
                Ok(data.len())
            })?;
            transfer.perform()
        };
        if too_long {
            return Err(Error::Invalid(format!("over {} bytes", self.limit)));
        }
        match sent {
            Ok(()) => match easy.response_code()? {
                200 => Ok(body),
                status => Err(Error::refused(status, String::new())),
            },
            Err(error) if error.code() == OTHER_KEY => Err(Error::OtherComputer),
            Err(error) if is_of_network(&error) => Err(Error::Unreachable(error)),
            Err(error) => Err(error.into()),
        }
    }
}

/// Whether the computer, or the way to it, failed, rather than the request.
fn is_of_network(error: &curl::Error) -> bool {
    error.is_couldnt_connect()
        || error.is_operation_timedout()
        || error.is_ssl_connect_error()
        || error.is_send_error()
        || error.is_recv_error()
        || error.is_got_nothing()
        || error.is_partial_file()
}
