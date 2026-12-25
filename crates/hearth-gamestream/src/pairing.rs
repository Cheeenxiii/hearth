//! Pairing with a computer: the console shows four digits, and the player types them there.

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use rustix::rand::{GetRandomFlags, getrandom};

use crate::computer::Computer;
use crate::host::{self, Host};
use crate::http::{Credentials, Request};
use crate::library::{KeyPair, Library, PairingRequest, PairingStep};
use crate::{Error, Result};

/// How long the player has to type the digits. Sunshine keeps them five minutes: a little
/// less here, so that the console always knows that they expired.
const TYPING_TIMEOUT: Duration = Duration::from_secs(5 * 60 - 10);

const ANSWER_LIMIT: usize = 16 * 1024;

/// Pairs with the computer that answers in clear at `address`, and keeps it in `directory`,
/// which is empty. The computer names the console `console` until the digits are typed; the
/// player then names it there. `show` is given the digits, once the computer is known to
/// answer.
pub fn pair(
    library: &Library,
    address: SocketAddr,
    console: &str,
    directory: &Path,
    show: impl FnOnce(&str) -> Result<()>,
) -> Result<Computer> {
    let https_address = SocketAddr::new(address.ip(), host::ask(address)?.https_port);
    let client = library.generate_key_pair()?;
    // First, so that nothing is left to fail here once the computer knows the console.
    client.save(directory)?;
    let digits = format!("{:04}", u32::from_ne_bytes(random()?) % 10_000);
    // Sunshine keeps an attempt that was left for minutes, and refuses another of the same
    // name.
    let attempt = format!("{:016X}", u64::from_ne_bytes(random()?));
    show(&digits)?;

    let route = Route {
        library,
        address,
        https_address,
        client: &client,
    };
    let host_certificate = route.follow(&digits, &attempt, console)?;
    let mut computer = Computer {
        name: String::new(),
        address: https_address,
        hardware_address: None,
        host_certificate,
        client,
    };
    let info = Host::new(library, &computer)?.info()?;
    computer.name = info.name;
    computer.hardware_address = info.hardware_address;
    computer.save(directory)?;
    Ok(computer)
}

struct Route<'a> {
    library: &'a Library,
    address: SocketAddr,
    https_address: SocketAddr,
    client: &'a KeyPair,
}

impl Route<'_> {
    /// Goes through the pairing, and gives the certificate that the computer proved to have.
    fn follow(&self, digits: &str, attempt: &str, console: &str) -> Result<String> {
        let mut pairing = self.library.pair(digits, self.client, attempt, console)?;
        let mut answer = None;
        let mut host_certificate = None;
        let mut failure = None;
        loop {
            let request = match pairing.next(answer.as_deref()) {
                Ok(PairingStep::Send(request)) => request,
                Ok(PairingStep::Paired) => break,
                Err(Error::NoAnswer) => return Err(failure.unwrap_or(Error::NoAnswer)),
                Err(error) => return Err(error),
            };
            answer = match self.send(&request) {
                Ok(body) => Some(body),
                Err(error) => {
                    // The first is the reason: the library then asks the computer to forget
                    // the attempt, which may fail too.
                    failure.get_or_insert(error);
                    None
                }
            };
            host_certificate = request.host_certificate.or(host_certificate);
        }
        host_certificate.ok_or(Error::Pairing("the computer never proved who it is"))
    }

    fn send(&self, request: &PairingRequest) -> Result<Vec<u8>> {
        let host_key = request
            .host_certificate
            .as_deref()
            .map(|certificate| self.library.public_key(certificate))
            .transpose()?;
        let sent = Request {
            address: if host_key.is_some() {
                self.https_address
            } else {
                self.address
            },
            path: &request.path,
            query: &request.query,
            credentials: host_key.as_deref().map(|host_key| Credentials {
                certificate: &self.client.certificate,
                key: &self.client.key,
                host_key,
            }),
            timeout: request.timeout.unwrap_or(TYPING_TIMEOUT),
            limit: ANSWER_LIMIT,
        }
        .send();
        match sent {
            Err(Error::Unreachable(error))
                if request.timeout.is_none() && error.is_operation_timedout() =>
            {
                Err(Error::Expired)
            }
            sent => sent,
        }
    }
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    // The kernel gives this few bytes whole.
    getrandom(&mut bytes, GetRandomFlags::empty()).map_err(std::io::Error::from)?;
    Ok(bytes)
}
