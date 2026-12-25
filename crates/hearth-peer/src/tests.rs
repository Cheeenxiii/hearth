//! A node before a device that does not keep to the protocol.

#[path = "../tests/home/mod.rs"]
mod home;

use std::net::SocketAddr;
use std::sync::Arc;

use home::{Error, Member, TestResult, bytes, game, introduce, player};
use quinn::RecvStream;
use serde_json::{Value, json};

use crate::devices::{DeviceKind, Statements};
use crate::key::SecretKey;
use crate::message::{Answer, REQUEST_LIMIT, Request};
use crate::node::{Event, PairingFailure};
use crate::pairing::{Introduction, Random, Side};
use crate::transport::{Connection, Guests, Transport, TransportError, Use};
use crate::wire;

const LIMIT: usize = 1 << 20;

/// The other end of a connection, which says whatever a test wants.
struct Stranger {
    key: SecretKey,
    transport_key: SecretKey,
    guests: Arc<Guests>,
    transport: Transport,
}

impl Stranger {
    fn new() -> Result<Self, Error> {
        Self::with_keys(SecretKey::generate()?, SecretKey::generate()?)
    }

    fn with_keys(key: SecretKey, transport_key: SecretKey) -> Result<Self, Error> {
        let guests = Arc::new(Guests::default());
        guests.set_pairing(true);
        let address = SocketAddr::from(([127, 0, 0, 1], 0));
        Ok(Self {
            transport: Transport::open_at(&transport_key, guests.clone(), address)?,
            key,
            transport_key,
            guests,
        })
    }

    fn introduction(&self, name: &str) -> Introduction {
        let transport = self.transport_key.public();
        Introduction::new(&self.key, &transport, DeviceKind::Console, name)
    }

    fn side(&self) -> Side {
        Side {
            key: self.key.public(),
            transport: self.transport_key.public(),
        }
    }

    /// Asks `member` to pair, and returns its reply and what is needed to go on.
    async fn ask_to_pair(
        &self,
        member: &Member,
        introduction: &Introduction,
        random: &Random,
    ) -> Result<(Connection, quinn::SendStream, RecvStream), Error> {
        let connection = self
            .transport
            .connect(member.address(), Use::Pairing)
            .await?;
        let (mut sending, receiving) = connection.streams().open_bi().await?;
        let opening = json!({ "pair": {
            "introduction": introduction,
            "commitment": random.commitment(&self.side()),
        }});
        wire::send(&mut sending, &opening, LIMIT).await?;
        Ok((connection, sending, receiving))
    }
}

/// The next event about the pairing itself.
async fn next_step(member: &mut Member) -> Result<Event, Error> {
    member
        .wait_for("a step of the pairing", |event| {
            (!matches!(event, Event::Candidates(_))).then_some(event)
        })
        .await
}

/// Sends `text` as it is, and gives the answer.
async fn say(connection: &Connection, text: &[u8]) -> Result<Answer, Error> {
    let (mut sending, mut receiving) = connection.streams().open_bi().await?;
    let size = u32::try_from(text.len())?;
    sending.write_all(&size.to_be_bytes()).await?;
    sending.write_all(text).await?;
    sending.finish()?;
    Ok(wire::receive(&mut receiving, LIMIT).await?)
}

/// A console, and a connection of its home that the test speaks over.
async fn known_connection() -> Result<(Member, Stranger, Connection), Error> {
    let one = Member::console("One").await?;
    let other = Member::off("Other", DeviceKind::Console)?;
    introduce(&one, &other)?;
    let Member { key, transport, .. } = other;
    let stranger = Stranger::with_keys(key, transport)?;
    stranger.guests.set([one.device().transport], []);
    // The console may not have read its list yet.
    let connection = loop {
        let connected = stranger.transport.connect(one.address(), Use::Exchange);
        let connection = match connected.await {
            Ok(connection) => connection,
            Err(TransportError::Refused) => continue,
            Err(error) => return Err(error.into()),
        };
        if say(&connection, br#""changed""#).await.is_ok() {
            break connection;
        }
    };
    Ok((one, stranger, connection))
}

#[tokio::test]
async fn a_changed_random_value_shows_no_digits() -> TestResult {
    let mut one = Member::console("One").await?;
    one.node()?.open_pairing();
    let stranger = Stranger::new()?;
    let introduction = stranger.introduction("Stranger");
    let (_connection, mut sending, mut receiving) = stranger
        .ask_to_pair(&one, &introduction, &Random::generate()?)
        .await?;
    let _reply: Value = wire::receive(&mut receiving, LIMIT).await?;
    wire::send(&mut sending, &Random::generate()?, LIMIT).await?;
    assert_eq!(
        next_step(&mut one).await?,
        Event::PairingFailed(PairingFailure::Different)
    );
    let verdict: String = wire::receive(&mut receiving, LIMIT).await?;
    assert_eq!(verdict, "different");
    Ok(())
}

#[tokio::test]
async fn a_device_that_proves_no_key_is_neither_listed_nor_paired() -> TestResult {
    let mut one = Member::console("One").await?;
    one.node()?.open_pairing();
    let stranger = Stranger::new()?;
    let stolen = Introduction {
        key: SecretKey::generate()?.public(),
        ..stranger.introduction("Stolen")
    };
    let unreadable = stranger.introduction("a\nb");
    let copy = Introduction {
        key: one.id(),
        ..stranger.introduction("Copy")
    };
    for (introduction, failure) in [
        (stolen, PairingFailure::Different),
        (unreadable, PairingFailure::Different),
        (copy, PairingFailure::SameKey),
    ] {
        let random = Random::generate()?;
        let asked = stranger.ask_to_pair(&one, &introduction, &random).await?;
        let step = one.wait_for("a step", Some).await?;
        assert_eq!(step, Event::PairingFailed(failure));
        drop(asked);
    }
    Ok(())
}

#[tokio::test]
async fn one_device_pairs_at_a_time() -> TestResult {
    let mut one = Member::console("One").await?;
    one.node()?.open_pairing();
    let (first, second) = (Stranger::new()?, Stranger::new()?);
    let random = Random::generate()?;
    let introduction = first.introduction("First");
    let (connection, mut sending, mut receiving) =
        first.ask_to_pair(&one, &introduction, &random).await?;
    let reply: Value = wire::receive(&mut receiving, LIMIT).await?;
    assert_eq!(reply["pair"]["introduction"]["name"], "One");
    wire::send(&mut sending, &random, LIMIT).await?;
    assert!(matches!(next_step(&mut one).await?, Event::Compare { .. }));

    let introduction = second.introduction("Second");
    let (_other, _sending, mut receiving) =
        second.ask_to_pair(&one, &introduction, &random).await?;
    let reply: Value = wire::receive(&mut receiving, LIMIT).await?;
    assert_eq!(reply, json!({ "no": "busy" }));
    // The first leaves while the player compares.
    connection.close(crate::transport::Closing::Done);
    assert_eq!(
        next_step(&mut one).await?,
        Event::PairingFailed(PairingFailure::Lost)
    );
    Ok(())
}

#[tokio::test]
async fn a_device_that_says_nothing_is_given_up() -> TestResult {
    let mut one = Member::console("One").await?;
    one.node()?.open_pairing();
    let stranger = Stranger::new()?;
    let introduction = stranger.introduction("Silent");
    let _asked = stranger
        .ask_to_pair(&one, &introduction, &Random::generate()?)
        .await?;
    assert_eq!(
        next_step(&mut one).await?,
        Event::PairingFailed(PairingFailure::Lost)
    );
    Ok(())
}

#[tokio::test]
async fn nothing_is_given_before_the_lists_are_exchanged() -> TestResult {
    let (one, stranger, connection) = known_connection().await?;
    let key = one
        .store
        .play(player(), game("A"), &[("a", bytes(1, 10))])?;
    // The console asks for the list first, and this device keeps it waiting.
    let (mut sending, mut receiving) = connection.streams().accept_bi().await?;
    let asked: Request = wire::receive(&mut receiving, LIMIT).await?;
    assert!(matches!(asked, Request::Devices(_)));
    let saves = connection.clone();
    let mut saves = tokio::spawn(async move {
        say(&saves, br#""saves""#)
            .await
            .map_err(|error| error.to_string())
    });
    let players = connection.clone();
    tokio::select! {
        answer = &mut saves => return Err(format!("told too soon: {answer:?}").into()),
        // An answer that needs no list comes meanwhile.
        done = say(&players, br#""changed""#) => assert_eq!(done?, Answer::Done),
    }
    wire::send(&mut sending, &Answer::Devices(Statements::default()), LIMIT).await?;
    let Answer::Saves(heads) = saves.await?? else {
        return Err("no saves".into());
    };
    assert_eq!(heads.len(), 1);
    assert_eq!(heads[0].key, key);
    drop(stranger);
    Ok(())
}

#[tokio::test]
async fn an_unknown_request_is_answered_and_noise_is_not() -> TestResult {
    let (_one, stranger, connection) = known_connection().await?;
    let (mut sending, mut receiving) = connection.streams().accept_bi().await?;
    let _asked: Request = wire::receive(&mut receiving, LIMIT).await?;
    wire::send(&mut sending, &Answer::Devices(Statements::default()), LIMIT).await?;
    for later in [&br#""later""#[..], br#"{"later":{"a":[1]}}"#] {
        assert_eq!(say(&connection, later).await?, Answer::Unsupported);
    }
    assert!(say(&connection, b"{").await.is_err());
    connection.closed().await;
    drop(stranger);

    // So is one that announces too much, before any of it is read.
    let (_one, _stranger, connection) = known_connection().await?;
    let (mut sending, _receiving) = connection.streams().open_bi().await?;
    let size = u32::try_from(REQUEST_LIMIT + 1)?;
    sending.write_all(&size.to_be_bytes()).await?;
    connection.closed().await;
    Ok(())
}
