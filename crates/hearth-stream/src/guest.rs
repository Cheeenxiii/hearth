//! A console that shows a game which runs on another one.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;

use str0m::Event;
use str0m::change::{SdpAnswer, SdpPendingOffer};
use str0m::channel::{ChannelConfig, Reliability};
use str0m::format;
use str0m::media::{Direction, KeyframeRequestKind, MediaKind, MediaTime, Mid, Pt};
use str0m::rtp::RtpPacket;

use crate::controls::Sender;
use crate::identity::{Fingerprint, Identity};
use crate::message::{
    CONTROLLERS, CONTROLS, ControllerKind, ControllerState, PROTOCOL, Reason, State, Touches,
    WORDS, Word,
};
use crate::peer::{Datagram, Happening, LONGEST_EXCHANGE, Output, Peer, Session, configuration};
use crate::picture::{Assembler, Codec, Picture, Sound};
use crate::{Error, Result};

/// What a session with the console of a game is made of.
#[derive(Clone, Copy, Debug)]
pub struct GuestSettings<'a> {
    pub identity: &'a Identity,
    /// The console that runs the game.
    pub console: Fingerprint,
    /// Where that console reaches this one: the addresses of the sockets of this session.
    pub addresses: &'a [SocketAddr],
    /// What can be decoded here.
    pub codecs: &'a [Codec],
}

/// What comes from the console of the game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuestEvent {
    Connected,
    /// One that can be decoded: it is whole, or all that it refers to came before.
    Picture(Picture),
    /// A packet of sound, as soon as it comes. The numbers count them: one that is left out is
    /// late or lost, and the packet after it holds a copy of it to decode in its place.
    Sound(u64, Sound),
    /// Until the next one for this controller, with the strengths of `FF_RUMBLE`.
    Vibrate {
        controller: u8,
        strong: u16,
        weak: u16,
    },
    /// The game is paused.
    Pause,
    /// The game goes on.
    Resume,
    /// Whether the link is too weak for the picture, which then stops until it is not.
    Weak(bool),
}

/// A session with the console of a game.
pub struct Guest {
    peer: Peer,
    video: Mid,
    pending: Option<SdpPendingOffer>,
    codecs: Vec<Codec>,
    pictures: Option<(Pt, Assembler)>,
    sound: Pt,
    controllers: [bool; CONTROLLERS as usize],
    sender: Sender,
    events: VecDeque<GuestEvent>,
}

impl Session for Guest {
    type Event = GuestEvent;

    fn receive(&mut self, now: Instant, datagram: &Datagram) {
        self.peer.receive(now, datagram);
    }

    fn tick(&mut self, now: Instant) {
        if self.peer.connected() {
            self.ask(now);
            loop {
                let unconfirmed = self.peer.unconfirmed();
                let Some(message) = self.sender.due(now, unconfirmed) else {
                    break;
                };
                self.peer.send_state(&message);
            }
        }
        self.peer.tick(now);
    }

    fn poll(&mut self) -> Output<Self::Event> {
        loop {
            if let Some(event) = self.events.pop_front() {
                return Output::Event(event);
            }
            match self.peer.poll() {
                Output::Send(datagram) => return Output::Send(datagram),
                Output::Event(happening) => self.handle(happening),
                Output::Wait(at) => return Output::Wait(self.wake().map_or(at, |w| at.min(w))),
                Output::Over(end) => return Output::Over(end),
            }
        }
    }

    fn leave(&mut self, now: Instant, reason: Reason) {
        self.peer.leave(now, reason);
    }
}

impl Guest {
    /// Makes the offer for the console of the game, whose answer is for [`Guest::accept`].
    pub fn offer(now: Instant, settings: &GuestSettings<'_>) -> Result<(Self, String)> {
        // The pictures are put together here, which bounds what they take and how long one
        // that misses a part is waited for.
        let mut configuration = configuration(settings.identity).set_rtp_mode(true);
        for codec in settings.codecs {
            codec.enable(configuration.codec_config());
        }
        let sound = configuration
            .codec_config()
            .find(|params| params.spec().codec == format::Codec::Opus)
            .map(|params| params.pt())
            .ok_or(Error::Codec)?;
        let mut peer = Peer::new(now, configuration, settings.console, settings.addresses)?;
        let mut changes = peer.rtc().sdp_api();
        let video = changes.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
        changes.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None);
        changes.add_channel_with_config(ChannelConfig {
            label: CONTROLS.to_owned(),
            ordered: false,
            reliability: Reliability::MaxRetransmits { retransmits: 0 },
            protocol: PROTOCOL.to_owned(),
            ..ChannelConfig::default()
        });
        changes.add_channel_with_config(ChannelConfig {
            label: WORDS.to_owned(),
            protocol: PROTOCOL.to_owned(),
            ..ChannelConfig::default()
        });
        let (offer, pending) = changes.apply().ok_or(Error::Codec)?;
        let guest = Self {
            peer,
            video,
            pending: Some(pending),
            codecs: settings.codecs.to_vec(),
            pictures: None,
            sound,
            controllers: [false; CONTROLLERS as usize],
            sender: Sender::new(),
            events: VecDeque::new(),
        };
        Ok((guest, offer.to_sdp_string()))
    }

    /// Takes the answer of the console and connects to it. Gives what the pictures are in.
    pub fn accept(&mut self, now: Instant, answer: &str) -> Result<Codec> {
        let exchange = |error: &dyn ToString| Error::Exchange(error.to_string());
        let pending = self
            .pending
            .take()
            .ok_or_else(|| Error::Exchange("there was one already".to_owned()))?;
        if answer.len() > LONGEST_EXCHANGE {
            return Err(Error::Exchange("it is too long".to_owned()));
        }
        let answer = SdpAnswer::from_sdp_string(answer).map_err(|error| exchange(&error))?;
        let rtc = self.peer.rtc();
        rtc.sdp_api()
            .accept_answer(pending, answer)
            .map_err(|error| exchange(&error))?;
        let formats = rtc.media(self.video).map_or(&[][..], |m| m.remote_pts());
        let (format, codec) = formats
            .iter()
            .find_map(|&format| {
                let params = rtc.codec_config().find(|params| params.pt() == format)?;
                Some((format, Codec::of_library(params.spec().codec)?))
            })
            .filter(|(_, codec)| self.codecs.contains(codec))
            .ok_or(Error::Codec)?;
        self.pictures = Some((format, Assembler::new(codec)));
        self.peer.exchanged(now);
        Ok(codec)
    }

    /// Asks for a whole picture when it is time.
    fn ask(&mut self, now: Instant) {
        let Some((_, pictures)) = &mut self.pictures else {
            return;
        };
        if pictures.asks(now)
            && let Some(stream) = self
                .peer
                .rtc()
                .direct_api()
                .stream_rx_by_mid(self.video, None)
        {
            stream.request_keyframe(KeyframeRequestKind::Pli);
        }
    }

    fn wake(&self) -> Option<Instant> {
        if !self.peer.connected() {
            return None;
        }
        let pictures = self.pictures.as_ref().and_then(|(_, p)| p.wake());
        [pictures, self.sender.wake()].into_iter().flatten().min()
    }

    fn handle(&mut self, happening: Happening) {
        match happening {
            Happening::Connected => self.events.push_back(GuestEvent::Connected),
            Happening::Word(word) => self.hear(word),
            // The console has no states to tell.
            Happening::State(_) => self.peer.refuse(),
            Happening::Media(Event::RtpPacket(packet)) => self.take(packet),
            Happening::Media(_) => {}
        }
    }

    fn hear(&mut self, word: Word) {
        let event = match word {
            Word::Vibrate {
                controller,
                strong,
                weak,
            } => GuestEvent::Vibrate {
                controller,
                strong,
                weak,
            },
            Word::Pause => GuestEvent::Pause,
            Word::Resume => GuestEvent::Resume,
            Word::Weak(weak) => GuestEvent::Weak(weak),
            _ => return self.peer.refuse(),
        };
        self.events.push_back(event);
    }

    fn take(&mut self, packet: RtpPacket) {
        let format = packet.header.payload_type;
        let number = *packet.seq_no;
        if format == self.sound {
            let sound = Sound {
                data: packet.payload,
                time: packet.time.into(),
            };
            self.events.push_back(GuestEvent::Sound(number, sound));
            return;
        }
        let Some((_, pictures)) = self.pictures.as_mut().filter(|(f, _)| *f == format) else {
            return;
        };
        let frequency = packet.time.frequency();
        pictures.push(
            packet.timestamp,
            number,
            packet.time.numer(),
            packet.header.marker,
            packet.payload,
        );
        while let Some((data, whole, time)) = pictures.pop() {
            self.events.push_back(GuestEvent::Picture(Picture {
                data: Arc::from(data),
                whole,
                time: MediaTime::new(time, frequency).into(),
            }));
        }
    }

    /// Says that a picture could not be decoded: the next one that comes is whole.
    pub fn refuse_picture(&mut self) {
        if let Some((_, pictures)) = &mut self.pictures {
            pictures.refuse();
        }
    }

    /// Gives the game a controller, `number` from 0 and below [`CONTROLLERS`]. One that is there
    /// already leaves first.
    pub fn connect(&mut self, now: Instant, number: u8, kind: ControllerKind) {
        self.disconnect(now, number);
        if let Some(connected) = self.controllers.get_mut(usize::from(number)) {
            *connected = true;
            self.peer.say(now, Word::Connected(number, kind));
            self.hold(now, number, ControllerState::default());
        }
    }

    /// Takes a controller from the game.
    pub fn disconnect(&mut self, now: Instant, number: u8) {
        if self.is_connected(number) {
            self.controllers[usize::from(number)] = false;
            self.sender.forget(number);
            self.peer.say(now, Word::Gone(number));
        }
    }

    /// Tells what is held on a controller that the game has.
    pub fn hold(&mut self, now: Instant, number: u8, state: ControllerState) {
        if self.is_connected(number) {
            self.sender.set(now, State::Controller(number, state));
        }
    }

    /// Tells which fingers are on the picture.
    pub fn touch(&mut self, now: Instant, touches: Touches) {
        self.sender.set(now, State::Touches(touches));
    }

    /// Tells that HOME went down or up, on a controller or on the console itself.
    pub fn home(&mut self, now: Instant, controller: Option<u8>, down: bool) {
        if controller.is_none_or(|controller| self.is_connected(controller)) {
            self.peer.say(now, Word::Home { controller, down });
        }
    }

    fn is_connected(&self, number: u8) -> bool {
        matches!(self.controllers.get(usize::from(number)), Some(true))
    }

    /// Asks for a pause.
    pub fn pause(&mut self, now: Instant) {
        self.peer.say(now, Word::Pause);
    }

    /// Asks to go on.
    pub fn resume(&mut self, now: Instant) {
        self.peer.say(now, Word::Resume);
    }
}
