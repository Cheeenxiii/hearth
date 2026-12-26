//! An https server on this machine, for the checks of downloads.

use std::io::{self, BufRead as _, BufReader, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::thread;

use openssl::asn1::Asn1Time;
use openssl::ec::{EcGroup, EcKey};
use openssl::error::ErrorStack;
use openssl::hash::MessageDigest;
use openssl::nid::Nid;
use openssl::pkey::{PKey, PKeyRef, Private};
use openssl::ssl::{SslAcceptor, SslMethod, SslStream};
use openssl::x509::extension::SubjectAlternativeName;
use openssl::x509::{X509, X509Name};

const HOST: &str = "localhost";

/// The file that it has.
pub const QUEST: &str = "the quest";

pub struct Server {
    port: u16,
    /// The certificate that it proves its name with, as PEM.
    pub certificate: String,
}

impl Server {
    /// Serves until the process ends.
    pub fn start() -> anyhow::Result<Self> {
        let curve = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1)?;
        let key = PKey::from_ec_key(EcKey::generate(&curve)?)?;
        let certificate = certificate(&key)?;
        let mut acceptor = SslAcceptor::mozilla_modern_v5(SslMethod::tls())?;
        acceptor.set_private_key(&key)?;
        acceptor.set_certificate(&certificate)?;
        let acceptor = acceptor.build();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let acceptor = acceptor.clone();
                thread::spawn(move || {
                    // A client that has enough hangs up.
                    let _ = answer(client, &acceptor);
                });
            }
        });
        Ok(Self {
            port,
            certificate: String::from_utf8(certificate.to_pem()?)?,
        })
    }

    pub fn address(&self, path: &str) -> String {
        format!("https://{HOST}:{}{path}", self.port)
    }
}

/// A certificate for `localhost`, signed with its own key.
fn certificate(key: &PKeyRef<Private>) -> Result<X509, ErrorStack> {
    let mut name = X509Name::builder()?;
    name.append_entry_by_nid(Nid::COMMONNAME, HOST)?;
    let name = name.build();
    let mut certificate = X509::builder()?;
    certificate.set_version(2)?;
    certificate.set_subject_name(&name)?;
    certificate.set_issuer_name(&name)?;
    certificate.set_not_before(Asn1Time::days_from_now(0)?.as_ref())?;
    certificate.set_not_after(Asn1Time::days_from_now(1)?.as_ref())?;
    certificate.set_pubkey(key)?;
    let host = SubjectAlternativeName::new()
        .dns(HOST)
        .build(&certificate.x509v3_context(None, None))?;
    certificate.append_extension(host)?;
    certificate.sign(key, MessageDigest::sha256())?;
    Ok(certificate.build())
}

fn answer(client: TcpStream, acceptor: &SslAcceptor) -> io::Result<()> {
    let client = acceptor.accept(client).map_err(io::Error::other)?;
    let mut client = BufReader::new(client);
    let mut request = String::new();
    client.read_line(&mut request)?;
    let path = request.split(' ').nth(1).unwrap_or_default();
    let mut start = None;
    loop {
        let mut line = String::new();
        client.read_line(&mut line)?;
        let line = line.trim_end().to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(range) = line.strip_prefix("range: bytes=") {
            start = range.trim_end_matches('-').parse().ok();
        }
    }
    let mut client = client.into_inner();
    match (path, start) {
        ("/quest", Some(start)) => match QUEST.get(start..).filter(|rest| !rest.is_empty()) {
            Some(rest) => {
                let end = QUEST.len();
                let range = format!("Content-Range: bytes {start}-{}/{end}\r\n", end - 1);
                send(&mut client, "206 Partial Content", &range, rest)?;
            }
            None => send(&mut client, "416 Range Not Satisfiable", "", "")?,
        },
        ("/quest" | "/whole", _) => send(&mut client, "200 OK", "", QUEST)?,
        ("/moved", _) => send(&mut client, "302 Found", "Location: /quest\r\n", "")?,
        ("/plain", _) => {
            let place = "Location: http://localhost/quest\r\n";
            send(&mut client, "302 Found", place, "")?;
        }
        ("/explained", _) => send(&mut client, "302 Found", "", QUEST)?,
        ("/cut", _) => {
            let length = QUEST.len();
            write!(
                client,
                "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\nTHE "
            )?;
        }
        ("/nowhere", _) => send(&mut client, "302 Found", "", "")?,
        ("/busy", _) => send(&mut client, "503 Service Unavailable", "", "")?,
        ("/endless", _) => {
            client.write_all(b"HTTP/1.1 200 OK\r\n\r\n")?;
            loop {
                client.write_all(QUEST.as_bytes())?;
            }
        }
        _ => send(&mut client, "404 Not Found", "", "")?,
    }
    client.shutdown().map(drop).map_err(io::Error::other)
}

fn send(
    client: &mut SslStream<TcpStream>,
    status: &str,
    headers: &str,
    body: &str,
) -> io::Result<()> {
    write!(
        client,
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}
