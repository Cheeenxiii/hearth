//! What both roles share: the connection to the other end, the two channels, and how it ends.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use str0m::channel::ChannelId;
use str0m::net::{Protocol, Receive};
use str0m::rtp::Extension;
use str0m::{Candidate, Event, Input, Output as LibraryOutput, Rtc, RtcConfig};

use crate::identity::{Fingerprint, Identity};
use crate::message::{CONTROLS, LONGEST, PROTOCOL, Reason, WORDS, Word};
use crate::{End, Error, Result};

/// How long the other end may say nothing before it is taken for gone.
pub const SILENCE: Duration = Duration::from_secs(3);
/// How long the other end has to connect, once both halves of the exchange are made.
pub const ARRIVAL: Duration = Duration::from_secs(10);
/// Longest half of an exchange, in bytes. That of a browser has about 10,000.
pub const LONGEST_EXCHANGE: usize = 64 * 1024;

/// How often each end says that it is there, so that a silence means what it should while
/// nothing is played.
const HERE: Duration = Duration::from_secs(1);
/// How long a goodbye has to arrive before the connection closes.
const GOODBYE: Duration = Duration::from_millis(300);
/// How long the connection has to close.
const CLOSING: Duration = Duration::from_millis(100);

/// Most bytes that wait in the channels: far more than both hold when the other end listens.
const UNSENT: usize = 16 * 1024;
/// Most messages of a second. Four controllers and the fingers, 250 times each, make 1250.
const STATES_PER_SECOND: u32 = 2000;
const WORDS_PER_SECOND: u32 = 200;
/// Most failures in a row that the connection outlives.
const FAILURES: u32 = 16;

/// A datagram to send, or one that came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Datagram {
    pub from: SocketAddr,
    pub to: SocketAddr,
    pub data: Vec<u8>,
}

/// What a session wants next.
#[derive(Debug)]
pub enum Output<E> {
    /// This datagram has to leave from one of the addresses that the session was given.
    Send(Datagram),
    Event(E),
    /// Nothing until then but what comes from outside. When it is past, the session needs its
    /// `tick` at once.
    Wait(Instant),
    /// The session is over, and does nothing more.
    Over(End),
}

/// Either end of a session, without sockets and without a clock.
pub trait Session {
    type Event;

    /// Takes a datagram that came to one of the addresses of this session.
    fn receive(&mut self, now: Instant, datagram: &Datagram);

    /// Does what is due, once the time that the session waited for has come. Before it, this
    /// does no harm.
    fn tick(&mut self, now: Instant);

    /// What the session wants next. It has to be asked after each call, of whatever kind, until
    /// it waits: a call before that can lose what the one before it brought.
    fn poll(&mut self) -> Output<Self::Event>;

    /// Ends the session, and tells the other end why.
    fn leave(&mut self, now: Instant, reason: Reason);
}

/// What happened, for the role.
#[expect(clippy::large_enum_variant, reason = "one at a time, handled at once")]
pub(crate) enum Happening {
    /// The other end is there, and is the one that is expected.
    Connected,
    Word(Word),
    /// A message of the channel of the states.
    State(Vec<u8>),
    /// What concerns the picture and the sound.
    Media(Event),
}

struct Ending {
    end: End,
    /// Whether the goodbye had its time.
    closing: bool,
    until: Instant,
}

pub(crate) struct Peer {
    rtc: Rtc,
    other: Fingerprint,
    controls: Option<ChannelId>,
    words: Option<ChannelId>,
    /// Words that wait for their channel.
    unsaid: VecDeque<Word>,
    connected: bool,
    /// Whether both channels are.
    open: bool,
    start: Instant,
    heard: Option<Instant>,
    next_here: Instant,
    states: Budget,
    said: Budget,
    failures: u32,
    ending: Option<Ending>,
    now: Instant,
}

/// The part of the configuration that both roles share.
pub(crate) fn configuration(identity: &Identity) -> RtcConfig {
    RtcConfig::new()
        .set_dtls_cert(identity.certificate())
        .clear_codecs()
        .enable_opus(true, false)
        .set_extension(5, Extension::PlayoutDelay)
        .set_snap_enabled(true)
        .set_sctp_max_message_size(LONGEST as u32)
        .set_sctp_max_buffered_amount(UNSENT)
}

impl Peer {
    pub fn new(
        now: Instant,
        configuration: RtcConfig,
        other: Fingerprint,
        addresses: &[SocketAddr],
    ) -> Result<Self> {
        let mut rtc = configuration.build(now);
        for &address in addresses {
            let candidate = Candidate::host(address, "udp")
                .map_err(|error| Error::Address(error.to_string()))?;
            rtc.add_local_candidate(candidate);
        }
        // The library then expects this one, whatever the exchange says.
        rtc.direct_api().set_remote_fingerprint(other.to_library());
        Ok(Self {
            rtc,
            other,
            controls: None,
            words: None,
            unsaid: VecDeque::new(),
            connected: false,
            open: false,
            start: now,
            heard: None,
            next_here: now,
            states: Budget::new(now, STATES_PER_SECOND),
            said: Budget::new(now, WORDS_PER_SECOND),
            failures: 0,
            ending: None,
            now,
        })
    }

    pub fn rtc(&mut self) -> &mut Rtc {
        &mut self.rtc
    }

    pub fn now(&self) -> Instant {
        self.now
    }

    /// Whether the other end is there and nobody leaves. The channels may open later: pictures
    /// and sound do not wait for them.
    pub fn connected(&self) -> bool {
        self.connected && self.ending.is_none()
    }

    /// Counts the time that the other end has to connect from here.
    pub fn exchanged(&mut self, now: Instant) {
        self.start = now;
    }

    pub fn receive(&mut self, now: Instant, datagram: &Datagram) {
        self.now = now;
        let Ok(contents) = datagram.data.as_slice().try_into() else {
            return;
        };
        let input = Input::Receive(
            now,
            Receive {
                proto: Protocol::Udp,
                source: datagram.from,
                destination: datagram.to,
                contents,
            },
        );
        // Anyone can send a datagram here. The library knows those of the other end by the
        // address that it proved to have, and by the password of the exchange.
        if self.rtc.accepts(&input) {
            self.heard = Some(now);
            // One that makes no sense is ignored: its address can be forged.
            let _ = self.rtc.handle_input(input);
        }
    }

    pub fn tick(&mut self, now: Instant) {
        self.now = now;
        self.watch();
        if self.open && now >= self.next_here {
            self.next_here = now + HERE;
            self.say(now, Word::Here);
        }
        if let Err(error) = self.rtc.handle_input(Input::Timeout(now)) {
            self.fail(&error.to_string());
        }
    }

    /// Ends the session when the other end is gone, and closes it when that is due.
    fn watch(&mut self) {
        let now = self.now;
        if let Some(ending) = &mut self.ending {
            if now >= ending.until {
                if ending.closing {
                    self.rtc.disconnect();
                } else {
                    self.close();
                }
            }
        } else if self.connected && !self.open && now >= self.start + ARRIVAL {
            self.refuse();
        } else if now >= self.patience() {
            let end = if self.connected {
                End::Silent
            } else {
                End::NeverCame
            };
            self.rtc.disconnect();
            self.ending = Some(Ending {
                end,
                closing: true,
                until: now,
            });
        }
    }

    /// Until when the other end may say nothing.
    fn patience(&self) -> Instant {
        match self.heard {
            Some(heard) if self.connected => heard + SILENCE,
            _ => self.start + ARRIVAL,
        }
    }

    pub fn poll(&mut self) -> Output<Happening> {
        loop {
            if !self.rtc.is_alive() {
                return Output::Over(self.end());
            }
            let output = match self.rtc.poll_output() {
                Ok(output) => {
                    self.failures = 0;
                    output
                }
                Err(error) => {
                    self.fail(&error.to_string());
                    continue;
                }
            };
            match output {
                LibraryOutput::Transmit(datagram) => {
                    return Output::Send(Datagram {
                        from: datagram.source,
                        to: datagram.destination,
                        data: datagram.contents.to_vec(),
                    });
                }
                LibraryOutput::Event(event) => {
                    if let Some(happening) = self.handle(event) {
                        return Output::Event(happening);
                    }
                }
                LibraryOutput::Timeout(at) => return Output::Wait(at.min(self.next_tick())),
            }
        }
    }

    fn next_tick(&self) -> Instant {
        match &self.ending {
            Some(ending) => ending.until,
            None if self.open => self.patience().min(self.next_here),
            None => self.patience().min(self.start + ARRIVAL),
        }
    }

    fn end(&mut self) -> End {
        if let Some(ending) = &self.ending {
            return ending.end.clone();
        }
        let other = self.other.to_library();
        match self.rtc.direct_api().remote_dtls_fingerprint() {
            Some(fingerprint) if *fingerprint != other => End::Stranger,
            _ => End::Failed("the connection closed".to_owned()),
        }
    }

    /// A failure is one of a single datagram or picture, unless they do not stop.
    fn fail(&mut self, error: &str) {
        self.failures += 1;
        if self.failures > FAILURES && self.rtc.is_alive() {
            self.rtc.disconnect();
            self.ending.get_or_insert(Ending {
                end: End::Failed(error.to_owned()),
                closing: true,
                until: self.now,
            });
        }
    }

    fn handle(&mut self, event: Event) -> Option<Happening> {
        match event {
            Event::Closed => {
                let until = self.now + CLOSING;
                self.ending.get_or_insert(Ending {
                    end: End::Closed,
                    closing: true,
                    until,
                });
                None
            }
            // One that leaves already says so there.
            Event::ChannelOpen(id, label) => {
                self.take_channel(id, &label);
                None
            }
            _ if self.ending.is_some() => None,
            Event::Connected => {
                self.connected = true;
                Some(Happening::Connected)
            }
            Event::ChannelClose(_) => {
                self.finish(End::Closed);
                None
            }
            Event::ChannelData(message) => self.read(message.id, message.binary, message.data),
            event => Some(Happening::Media(event)),
        }
    }

    /// Takes the channel `label`, if it is one of the two and in the same version.
    fn take_channel(&mut self, id: ChannelId, label: &str) {
        let channel = self.rtc.channel(id);
        let same = channel
            .as_ref()
            .and_then(|channel| channel.config())
            .is_some_and(|config| config.protocol == PROTOCOL);
        let place = match label {
            CONTROLS => &mut self.controls,
            WORDS => &mut self.words,
            _ => return self.refuse(),
        };
        let taken = place.replace(id).is_some();
        if taken || !same {
            return self.refuse();
        }
        if self.controls.is_none() || self.words.is_none() {
            return;
        }
        self.open = true;
        self.next_here = self.now + HERE;
        for word in std::mem::take(&mut self.unsaid) {
            self.write_word(word);
        }
    }

    fn read(&mut self, id: ChannelId, binary: bool, message: Vec<u8>) -> Option<Happening> {
        if !binary || message.len() > LONGEST {
            self.refuse();
            return None;
        }
        if self.controls == Some(id) {
            // Those that are left out are made up for by the next.
            return self
                .states
                .spend(self.now)
                .then_some(Happening::State(message));
        }
        match Word::read(&message) {
            Ok(Word::Goodbye(reason)) => {
                self.finish(End::Goodbye(reason));
                None
            }
            Ok(word) if self.said.spend(self.now) => {
                (word != Word::Here).then_some(Happening::Word(word))
            }
            _ => {
                self.refuse();
                None
            }
        }
    }

    /// Says `word` as soon as its channel is open.
    pub fn say(&mut self, now: Instant, word: Word) {
        self.now = now;
        if self.ending.is_some() {
            return;
        }
        if self.open {
            self.write_word(word);
        } else {
            self.unsaid.push_back(word);
        }
    }

    fn write_word(&mut self, word: Word) {
        if !self.write(self.words, &word.write()) {
            self.finish(End::Failed("the other end does not listen".to_owned()));
        }
    }

    /// Sends a message of the channel of the states, which may not arrive.
    pub fn send_state(&mut self, message: &[u8]) {
        self.write(self.controls, message);
    }

    /// Bytes of the channels that the other end has not said it has.
    pub fn unconfirmed(&mut self) -> usize {
        self.controls
            .and_then(|id| self.rtc.channel(id))
            .map_or(0, |mut channel| channel.buffered_amount())
    }

    fn write(&mut self, channel: Option<ChannelId>, message: &[u8]) -> bool {
        channel
            .and_then(|id| self.rtc.channel(id))
            .is_some_and(|mut channel| matches!(channel.write(true, message), Ok(true)))
    }

    /// Leaves, and says why.
    pub fn leave(&mut self, now: Instant, reason: Reason) {
        self.now = now;
        self.say_goodbye(reason, End::Left);
    }

    /// Ends with one that does not keep to the protocol.
    pub fn refuse(&mut self) {
        self.say_goodbye(Reason::NotUnderstood, End::NotUnderstood);
    }

    fn say_goodbye(&mut self, reason: Reason, end: End) {
        if self.ending.is_some() {
            return;
        }
        let goodbye = Word::Goodbye(reason);
        let said = self.write(self.words, &goodbye.write());
        if said || !self.open {
            self.unsaid.clear();
            self.unsaid.extend((!said).then_some(goodbye));
            self.ending = Some(Ending {
                end,
                closing: false,
                until: self.now + GOODBYE,
            });
        } else {
            self.finish(end);
        }
    }

    fn finish(&mut self, end: End) {
        if self.ending.is_none() {
            self.ending = Some(Ending {
                end,
                closing: false,
                until: self.now,
            });
            self.close();
        }
    }

    fn close(&mut self) {
        if self.rtc.close().is_err() {
            self.rtc.disconnect();
        }
        if let Some(ending) = &mut self.ending {
            ending.closing = true;
            ending.until = self.now + CLOSING;
        }
    }
}

/// How many messages are still read in this second.
struct Budget {
    most: u32,
    left: u32,
    since: Instant,
}

impl Budget {
    fn new(now: Instant, most: u32) -> Self {
        Self {
            most,
            left: most,
            since: now,
        }
    }

    fn spend(&mut self, now: Instant) -> bool {
        if now.saturating_duration_since(self.since) >= Duration::from_secs(1) {
            self.since = now;
            self.left = self.most;
        }
        let spent = self.left.checked_sub(1);
        self.left = spent.unwrap_or(0);
        spent.is_some()
    }
}
