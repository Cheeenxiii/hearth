//! A network on which time is a number: sessions of one process, and what lies between them.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::ops::Range;
use std::time::{Duration, Instant};

use anyhow::Result;
use hearth_stream::{
    Codec, Datagram, End, Fingerprint, Guest, GuestSettings, Host, HostEvent, HostSettings,
    Identity, Output, Rates, Session,
};
use rcgen::{CertificateParams, KeyPair, PKCS_ECDSA_P256_SHA256};

pub const RATES: Rates = Rates {
    floor: 1_000_000,
    start: 3_000_000,
    ceiling: 8_000_000,
};

/// A certificate and its key, both in DER.
pub struct Certified {
    pub certificate: Vec<u8>,
    pub key: Vec<u8>,
}

impl Certified {
    pub fn new() -> Result<Self> {
        let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)?;
        let certificate = CertificateParams::new(["hearth".to_owned()])?.self_signed(&key)?;
        Ok(Self {
            certificate: certificate.der().to_vec(),
            key: key.serialize_der(),
        })
    }

    pub fn identity(&self) -> Result<Identity> {
        Ok(Identity::new(self.certificate.clone(), self.key.clone())?)
    }
}

/// One way between two sessions.
#[derive(Clone)]
pub struct Way {
    pub delay: Duration,
    /// How much later than that some datagrams are, which then come after those behind them.
    pub jitter: Duration,
    /// How many of a hundred are lost.
    pub loss: u32,
    /// Bits of a second; what waits for longer than `QUEUE` is dropped.
    pub rate: Option<u32>,
    /// While nothing passes.
    pub cut: Range<Duration>,
    free: Option<Instant>,
}

const QUEUE: Duration = Duration::from_millis(100);

impl Way {
    /// That of a house where all goes well.
    pub fn new() -> Self {
        Self {
            delay: Duration::from_millis(2),
            jitter: Duration::ZERO,
            loss: 0,
            rate: None,
            cut: Duration::ZERO..Duration::ZERO,
            free: None,
        }
    }

    /// One that loses `loss` of a hundred, and mixes some up.
    pub fn poor(loss: u32) -> Self {
        Self {
            jitter: Duration::from_millis(4),
            loss,
            ..Self::new()
        }
    }

    pub fn narrow(rate: u32) -> Self {
        Self {
            rate: Some(rate),
            ..Self::new()
        }
    }

    pub fn cut(cut: Range<Duration>) -> Self {
        Self { cut, ..Self::new() }
    }

    /// When a datagram of `size` bytes that leaves now arrives, if it does.
    fn carry(
        &mut self,
        start: Instant,
        now: Instant,
        size: usize,
        dice: &mut Dice,
    ) -> Option<Instant> {
        if self.cut.contains(&(now - start)) || dice.below(100) < self.loss {
            return None;
        }
        let mut at = now;
        if let Some(rate) = self.rate {
            at = self.free.map_or(now, |free| free.max(now));
            if at > now + QUEUE {
                return None;
            }
            at += Duration::from_secs_f64((size + 28) as f64 * 8.0 / f64::from(rate));
            self.free = Some(at);
        }
        let late = dice.below(self.jitter.as_micros() as u32 + 1);
        // Most are not late.
        let late = if dice.below(4) == 0 { late } else { 0 };
        Some(at + self.delay + Duration::from_micros(late.into()))
    }
}

/// What another could make of a datagram: cut, changed, only its first byte right, sent again.
fn forge(datagram: &Datagram, dice: &mut Dice) -> Vec<Datagram> {
    let length = datagram.data.len();
    let with = |data| Datagram {
        data,
        ..datagram.clone()
    };
    let cut = datagram.data[..dice.below(length as u32) as usize].to_vec();
    let mut changed = datagram.data.clone();
    changed[dice.below(length as u32) as usize] ^= 1 << dice.below(8);
    let mut noise: Vec<_> = (0..length).map(|_| dice.below(256) as u8).collect();
    noise[0] = datagram.data[0];
    let elsewhere = Datagram {
        from: STRANGER.into(),
        ..datagram.clone()
    };
    vec![with(cut), with(changed), with(noise), elsewhere]
}

/// Numbers that look like chance, and are the same each time.
pub struct Dice(pub u32);

impl Dice {
    pub fn below(&mut self, limit: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((u64::from(self.0) * u64::from(limit)) >> 32) as u32
    }
}

/// A session and what it has said.
pub struct Side<S: Session> {
    pub session: S,
    pub events: Vec<(Instant, S::Event)>,
    pub over: Option<(Instant, End)>,
    wait: Instant,
}

impl<S: Session> Side<S> {
    fn new(session: S, now: Instant) -> Self {
        Self {
            session,
            events: Vec::new(),
            over: None,
            wait: now,
        }
    }

    /// Does `what`, and gives the datagrams that it brings.
    fn turn(&mut self, now: Instant, what: impl FnOnce(&mut S)) -> Vec<Datagram> {
        let mut datagrams = Vec::new();
        if self.over.is_some() {
            return datagrams;
        }
        what(&mut self.session);
        loop {
            match self.session.poll() {
                Output::Send(datagram) => datagrams.push(datagram),
                Output::Event(event) => self.events.push((now, event)),
                Output::Wait(until) => {
                    self.wait = until;
                    return datagrams;
                }
                Output::Over(end) => {
                    self.over = Some((now, end));
                    return datagrams;
                }
            }
        }
    }

    fn wait(&self) -> Option<Instant> {
        self.over.is_none().then_some(self.wait)
    }
}

/// A host and a guest, and the two ways between them.
pub struct Pair<G: Session = Guest> {
    pub host: Side<Host>,
    pub guest: Side<G>,
    pub down: Way,
    pub up: Way,
    start: Instant,
    pub now: Instant,
    travelling: BTreeMap<(Instant, u64), (bool, Datagram)>,
    count: u64,
    pub dice: Dice,
    /// Whether someone else sends changed copies of each datagram, under the same addresses and
    /// under another.
    pub forged: bool,
}

pub const HOST: ([u8; 4], u16) = ([192, 168, 1, 2], 5000);
pub const GUEST: ([u8; 4], u16) = ([192, 168, 1, 3], 6000);

const STRANGER: ([u8; 4], u16) = ([192, 168, 1, 66], 7000);

/// Who the two know, and in what the pictures are.
pub struct Meeting {
    pub host: Identity,
    pub guest: Identity,
    pub host_expects: Fingerprint,
    pub guest_expects: Fingerprint,
    pub codec: Codec,
}

impl Meeting {
    pub fn new(codec: Codec) -> Result<Self> {
        let (host, guest) = (Certified::new()?.identity()?, Certified::new()?.identity()?);
        Ok(Self {
            host_expects: guest.fingerprint(),
            guest_expects: host.fingerprint(),
            host,
            guest,
            codec,
        })
    }

    /// Brings both together over these ways down and up.
    pub fn pair(&self, start: Instant, down: Way, up: Way) -> Result<Pair> {
        let (mut guest, offer) = Guest::offer(start, &self.guest_settings(&[GUEST.into()]))?;
        let (host, answer) = self.answer(start, &offer)?;
        guest.accept(start, &answer)?;
        Ok(Pair::new(host, guest, start, down, up))
    }

    pub fn guest_settings<'a>(&'a self, addresses: &'a [SocketAddr]) -> GuestSettings<'a> {
        GuestSettings {
            identity: &self.guest,
            console: self.guest_expects,
            addresses,
            codecs: std::slice::from_ref(&self.codec),
        }
    }

    pub fn answer(&self, start: Instant, offer: &str) -> hearth_stream::Result<(Host, String)> {
        self.answer_at(start, offer, &[HOST.into()])
    }

    pub fn answer_at(
        &self,
        start: Instant,
        offer: &str,
        addresses: &[SocketAddr],
    ) -> hearth_stream::Result<(Host, String)> {
        let settings = HostSettings {
            identity: &self.host,
            device: self.host_expects,
            addresses,
            codec: self.codec,
            rates: RATES,
        };
        Host::answer(start, &settings, offer)
    }
}

impl<G: Session> Pair<G> {
    pub fn new(host: Host, guest: G, start: Instant, down: Way, up: Way) -> Self {
        Self {
            host: Side::new(host, start),
            guest: Side::new(guest, start),
            down,
            up,
            start,
            now: start,
            travelling: BTreeMap::new(),
            count: 0,
            dice: Dice(1),
            forged: false,
        }
    }

    pub fn host<R>(&mut self, what: impl FnOnce(&mut Host, Instant) -> R) -> Option<R> {
        let mut result = None;
        let now = self.now;
        let sent = self.host.turn(now, |host| result = Some(what(host, now)));
        self.carry(true, sent);
        result
    }

    pub fn guest<R>(&mut self, what: impl FnOnce(&mut G, Instant) -> R) -> Option<R> {
        let mut result = None;
        let now = self.now;
        let sent = self
            .guest
            .turn(now, |guest| result = Some(what(guest, now)));
        self.carry(false, sent);
        result
    }

    fn carry(&mut self, down: bool, datagrams: Vec<Datagram>) {
        for datagram in datagrams {
            let way = if down { &mut self.down } else { &mut self.up };
            let size = datagram.data.len();
            let Some(at) = way.carry(self.start, self.now, size, &mut self.dice) else {
                continue;
            };
            let mut arrive = |datagram| {
                self.count += 1;
                self.travelling.insert((at, self.count), (down, datagram));
            };
            if self.forged {
                forge(&datagram, &mut self.dice)
                    .into_iter()
                    .for_each(&mut arrive);
            }
            arrive(datagram);
        }
    }

    /// Lets the time go on until `end`.
    pub fn run(&mut self, end: Instant) {
        loop {
            let arrival = self.travelling.keys().next().map(|&(at, _)| at);
            let next = [arrival, self.host.wait(), self.guest.wait()]
                .into_iter()
                .flatten()
                .min();
            let Some(next) = next.filter(|&next| next <= end) else {
                self.now = end.max(self.now);
                return;
            };
            self.now = next.max(self.now);
            if arrival == Some(next)
                && let Some((_, (down, datagram))) = self.travelling.pop_first()
            {
                if down {
                    self.guest(|guest, now| guest.receive(now, &datagram));
                } else {
                    self.host(|host, now| host.receive(now, &datagram));
                }
            } else if self.host.wait() == Some(next) {
                self.host(|host, now| host.tick(now));
            } else {
                self.guest(|guest, now| guest.tick(now));
            }
        }
    }

    pub fn run_for(&mut self, time: Duration) {
        self.run(self.now + time);
    }

    pub fn host_events(&mut self) -> Vec<HostEvent> {
        self.host.events.drain(..).map(|(_, event)| event).collect()
    }

    pub fn guest_events(&mut self) -> Vec<G::Event> {
        self.guest
            .events
            .drain(..)
            .map(|(_, event)| event)
            .collect()
    }
}
