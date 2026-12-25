//! What a computer is asked: what it is, what it has, and to close a game.

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::thread;
use std::time::Duration;

use roxmltree::{Document, Node};
use serde::Serialize;

use crate::computer::Computer;
use crate::hex::bytes_of_hex;
use crate::http::{Credentials, Request};
use crate::library::{KeyPair, Library};
use crate::{Error, Result, discovery};

const TIMEOUT: Duration = Duration::from_secs(5);
/// Closing a game ends its programs, which Sunshine waits for.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(15);
/// Opening one first runs what the player asked Sunshine to run before.
const OPEN_TIMEOUT: Duration = Duration::from_secs(30);

/// Most bytes in an answer about the computer or its games.
const TEXT_LIMIT: usize = 1024 * 1024;
const COVER_LIMIT: usize = 16 * 1024 * 1024;
/// Most characters kept of a name or a title.
const NAME_LIMIT: usize = 200;

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Sunshine knows a console by its certificate and asks for this only for its form. The other
/// clients all send this one.
const UNIQUE_ID: &str = "uniqueid=0123456789ABCDEF";

/// What a computer says of itself.
#[derive(Debug, PartialEq, Eq)]
pub struct Info {
    /// Its own, whatever its addresses. Anything can claim it: a certificate proves who it is.
    pub id: String,
    pub name: String,
    /// Where it answers over HTTPS.
    pub https_port: u16,
    /// `None` in clear, when the program does not say it, and when it cannot tell.
    pub hardware_address: Option<[u8; 6]>,
    /// The number of the game open on it.
    pub open: Option<u32>,
    pub(crate) protocol: Protocol,
}

/// What the library of the protocol wants to know of a computer.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Protocol {
    pub version: String,
    pub geforce_version: String,
    pub codecs: i32,
}

/// A game, or another program, that a computer offers.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Game {
    /// Follows the title and the cover: it changes with either.
    pub number: u32,
    pub title: String,
}

/// A computer that answers on the network, paired or not.
#[derive(Debug, Serialize)]
pub struct Found {
    pub name: String,
    /// Where it answers in clear.
    pub address: SocketAddr,
}

/// The computers of the home network, by name.
pub fn find() -> Result<Vec<Found>> {
    let mut computers: Vec<_> =
        of_each(&discovery::find()?, |address| Ok((address, ask(address)?)));
    // One with both Wi-Fi and a cable answers on each.
    computers.sort_by(|(_, a), (_, b)| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    computers.dedup_by(|(_, a), (_, b)| a.id == b.id);
    Ok(computers
        .into_iter()
        .map(|(address, info)| Found {
            name: info.name,
            address,
        })
        .collect())
}

/// What `question` gets from each address, all asked at once: one that keeps silent holds up
/// none of the others.
fn of_each<T: Send>(
    addresses: &BTreeSet<SocketAddr>,
    question: impl Fn(SocketAddr) -> Result<T> + Sync,
) -> Vec<T> {
    let question = &question;
    thread::scope(|scope| {
        let asked: Vec<_> = addresses
            .iter()
            .map(|&address| (address, scope.spawn(move || question(address))))
            .collect();
        asked
            .into_iter()
            .filter_map(|(address, asked)| match asked.join().ok()? {
                Ok(answer) => Some(answer),
                Err(error) => {
                    eprintln!("{address}: {error}");
                    None
                }
            })
            .collect()
    })
}

/// Asks a computer in clear, which anyone may: before it is paired, or to learn where the one
/// at `address` answers over HTTPS.
pub fn ask(address: SocketAddr) -> Result<Info> {
    let body = Request {
        address,
        path: "/serverinfo",
        query: UNIQUE_ID,
        credentials: None,
        timeout: TIMEOUT,
        limit: TEXT_LIMIT,
    }
    .send()?;
    info(&body)
}

/// A paired computer, asked over HTTPS.
pub struct Host<'a> {
    address: SocketAddr,
    client: &'a KeyPair,
    host_key: String,
}

impl<'a> Host<'a> {
    pub fn new(library: &Library, computer: &'a Computer) -> Result<Self> {
        Ok(Self {
            address: computer.address,
            client: &computer.client,
            host_key: library.public_key(&computer.host_certificate)?,
        })
    }

    /// The same computer, at another address.
    fn at(&self, address: SocketAddr) -> Self {
        Self {
            address,
            client: self.client,
            host_key: self.host_key.clone(),
        }
    }

    pub fn info(&self) -> Result<Info> {
        info(&self.get("/serverinfo", UNIQUE_ID, TIMEOUT, TEXT_LIMIT)?)
    }

    /// Everything that it offers, in its order.
    pub fn games(&self) -> Result<Vec<Game>> {
        games(&self.get("/applist", UNIQUE_ID, TIMEOUT, TEXT_LIMIT)?)
    }

    /// The cover of a game, in PNG.
    pub fn cover(&self, number: u32) -> Result<Vec<u8>> {
        let query = format!("{UNIQUE_ID}&appid={number}&AssetType=2&AssetIdx=0");
        let cover = self.get("/appasset", &query, TIMEOUT, COVER_LIMIT)?;
        if !cover.starts_with(PNG_SIGNATURE) {
            return Err(Error::Invalid("a cover is not a PNG".to_owned()));
        }
        Ok(cover)
    }

    /// Closes the game `number`, if it is the one open: Sunshine closes whatever is open.
    pub fn close(&self, number: u32) -> Result<()> {
        if self.info()?.open == Some(number) {
            let body = self.get("/cancel", UNIQUE_ID, CLOSE_TIMEOUT, TEXT_LIMIT)?;
            read(&body, |_| Ok(()))?;
        }
        Ok(())
    }

    pub(crate) fn address(&self) -> SocketAddr {
        self.address
    }

    /// Opens the game `number`, or goes back to it if it is `open`, for a stream that `query`
    /// describes. The answer is where the stream is asked for.
    pub(crate) fn play(&self, number: u32, open: Option<u32>, query: &str) -> Result<String> {
        let path = match open {
            None => "/launch",
            Some(open) if open == number => "/resume",
            Some(other) => return Err(Error::OtherGame(other)),
        };
        let query = format!("{UNIQUE_ID}&appid={number}&{query}");
        let body = self.get(path, &query, OPEN_TIMEOUT, TEXT_LIMIT)?;
        read(&body, |root| Ok(child(root, "sessionUrl0")?.to_owned()))
    }

    fn get(&self, path: &str, query: &str, timeout: Duration, limit: usize) -> Result<Vec<u8>> {
        Request {
            address: self.address,
            path,
            query,
            credentials: Some(Credentials {
                certificate: &self.client.certificate,
                key: &self.client.key,
                host_key: &self.host_key,
            }),
            timeout,
            limit,
        }
        .send()
    }
}

/// Asks a paired computer what it is, first where it last answered. If it is no longer there,
/// it is looked for on the network, and `computer` is given its new address.
pub fn locate(library: &Library, computer: &mut Computer) -> Result<Info> {
    let host = Host::new(library, computer)?;
    let absent = match host.info() {
        Err(error @ (Error::Unreachable(_) | Error::OtherComputer)) => error,
        answer => return answer,
    };
    let answers = of_each(&discovery::find()?, |address| {
        let address = SocketAddr::new(address.ip(), ask(address)?.https_port);
        match host.at(address).info() {
            Err(error @ (Error::Unreachable(_) | Error::OtherComputer)) => Err(error),
            answer => Ok((address, answer)),
        }
    });
    let (address, answer) = answers.into_iter().next().ok_or(absent)?;
    computer.address = address;
    answer
}

/// Reads the root of an answer, once its status says that it is one.
fn read<T>(body: &[u8], answer: impl FnOnce(Node<'_, '_>) -> Result<T>) -> Result<T> {
    let text = std::str::from_utf8(body).map_err(|_| Error::Invalid("not in UTF-8".to_owned()))?;
    let document =
        Document::parse(text).map_err(|error| Error::Invalid(name(&error.to_string())))?;
    let root = document.root_element();
    match root.attribute("status_code").map(str::parse) {
        Some(Ok(200)) => answer(root),
        Some(Ok(status)) => {
            let message = root.attribute("status_message").unwrap_or_default();
            Err(Error::refused(status, name(message)))
        }
        _ => Err(Error::Invalid("without a status".to_owned())),
    }
}

fn info(body: &[u8]) -> Result<Info> {
    read(body, |root| {
        Ok(Info {
            id: name(child(root, "uniqueid")?),
            name: name(child(root, "hostname")?),
            https_port: number(root, "HttpsPort")?,
            hardware_address: child(root, "mac").ok().and_then(hardware_address),
            // Sunshine answers -1 rather than 0 while it closes one.
            open: number::<i32>(root, "currentgame")?
                .try_into()
                .ok()
                .filter(|&open| open != 0),
            protocol: Protocol {
                version: name(child(root, "appversion")?),
                geforce_version: name(child(root, "GfeVersion")?),
                codecs: number(root, "ServerCodecModeSupport")?,
            },
        })
    })
}

fn games(body: &[u8]) -> Result<Vec<Game>> {
    read(body, |root| {
        root.children()
            .filter(|node| node.has_tag_name("App"))
            .map(|game| {
                Ok(Game {
                    number: number(game, "ID")?,
                    title: name(child(game, "AppTitle")?),
                })
            })
            .collect()
    })
}

fn child<'a>(node: Node<'a, '_>, tag: &str) -> Result<&'a str> {
    node.children()
        .find(|child| child.has_tag_name(tag))
        .map(|child| child.text().unwrap_or_default())
        .ok_or_else(|| Error::Invalid(format!("without {tag}")))
}

fn number<T: std::str::FromStr>(node: Node<'_, '_>, tag: &str) -> Result<T> {
    let text = child(node, tag)?;
    text.parse()
        .map_err(|_| Error::Invalid(format!("{tag} is {:?}", name(text))))
}

/// A text for the player, on one line.
fn name(text: &str) -> String {
    text.trim()
        .chars()
        .filter(|character| !character.is_control())
        .take(NAME_LIMIT)
        .collect()
}

/// Reads `aa:bb:cc:dd:ee:ff`. Sunshine gives zeros when it does not know.
fn hardware_address(text: &str) -> Option<[u8; 6]> {
    let bytes = text.split(':').map(|digits| {
        let byte: [u8; 1] = bytes_of_hex(digits)?.try_into().ok()?;
        Some(byte[0])
    });
    let address = bytes.collect::<Option<Vec<_>>>()?.try_into().ok()?;
    (address != [0; 6]).then_some(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<root status_code="200"><hostname>Office</hostname><uniqueid>A1</uniqueid><HttpsPort>47984</HttpsPort>
<appversion>7.1</appversion><GfeVersion>3.23</GfeVersion>
<ServerCodecModeSupport>1</ServerCodecModeSupport><mac>0a:1b:2c:3d:4e:5f</mac><currentgame>0</currentgame></root>"#;

    #[test]
    fn a_computer_says_what_it_is() -> anyhow::Result<()> {
        let expected = Info {
            id: "A1".to_owned(),
            name: "Office".to_owned(),
            https_port: 47984,
            hardware_address: Some([0x0a, 0x1b, 0x2c, 0x3d, 0x4e, 0x5f]),
            open: None,
            protocol: Protocol {
                version: "7.1".to_owned(),
                geforce_version: "3.23".to_owned(),
                codecs: 1,
            },
        };
        assert_eq!(info(INFO.as_bytes())?, expected);
        let open = INFO.replace("<currentgame>0", "<currentgame>12");
        assert_eq!(info(open.as_bytes())?.open, Some(12));
        let closing = INFO.replace("<currentgame>0", "<currentgame>-1");
        assert_eq!(info(closing.as_bytes())?.open, None);
        Ok(())
    }

    #[test]
    fn an_answer_without_what_it_has_to_say_is_refused() {
        for (part, by) in [
            ("<HttpsPort>47984</HttpsPort>", ""),
            ("47984", "70000"),
            ("status_code=\"200\"", ""),
            ("</root>", ""),
        ] {
            let answer = info(INFO.replace(part, by).as_bytes());
            assert!(matches!(answer, Err(Error::Invalid(_))), "{part}");
        }
    }

    #[test]
    fn a_computer_that_forgot_the_console_is_told_from_one_that_refuses() {
        let forgotten = br#"<root status_code="401" status_message="Not authorized"/>"#;
        assert!(matches!(info(forgotten), Err(Error::NotPaired)));
        let refused = br#"<root status_code="503" status_message="Busy"/>"#;
        assert!(
            matches!(info(refused), Err(Error::Refused { status: 503, message }) if message == "Busy")
        );
    }

    #[test]
    fn games_are_listed_in_order() -> anyhow::Result<()> {
        let list = br#"<root status_code="200">
<App><IsHdrSupported>0</IsHdrSupported><AppTitle>Gears &amp; Co</AppTitle><ID>7</ID></App>
<App><AppTitle>Desktop</AppTitle><ID>3</ID></App></root>"#;
        let titles: Vec<_> = games(list)?
            .into_iter()
            .map(|game| (game.number, game.title))
            .collect();
        assert_eq!(
            titles,
            [(7, "Gears & Co".to_owned()), (3, "Desktop".to_owned())]
        );
        Ok(())
    }

    #[test]
    fn a_name_is_one_short_line() {
        assert_eq!(name(" A\nB\u{7} "), "AB");
        assert_eq!(name(&"é".repeat(500)).chars().count(), NAME_LIMIT);
    }

    #[test]
    fn a_hardware_address_is_whole_and_known() {
        assert_eq!(hardware_address("00:00:00:00:00:00"), None);
        assert_eq!(hardware_address("0a:1b:2c:3d:4e"), None);
        assert_eq!(hardware_address("0a:1b:2c:3d:4e:5f:60"), None);
        assert_eq!(hardware_address("0a:1b:2c:3d:4e:+f"), None);
    }
}
