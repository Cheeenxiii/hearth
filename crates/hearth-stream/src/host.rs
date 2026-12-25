//! The console where the game runs, towards one device that shows it: a browser, or another
//! Hearth.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use str0m::Event;
use str0m::bwe::{Bitrate, BweKind};
use str0m::change::SdpOffer;
use str0m::format;
use str0m::media::{Frequency, MediaKind, MediaTime, Mid, Pt};

use crate::audience::Rates;
use crate::controls::Receiver;
use crate::identity::{Fingerprint, Identity};
use crate::message::{ControllerKind, ControllerState, Reason, State, Touches, Word};
use crate::peer::{Datagram, Happening, LONGEST_EXCHANGE, Output, Peer, Session, configuration};
use crate::picture::{Codec, Picture, Sound};
use crate::{Error, Result};

/// Most of what the link carries that the pictures take. The rest is for what is sent again,
/// and for what the link loses before its measure follows.
const SHARE: f64 = 0.85;
/// Bits of a second that the sound takes, with the headers of its packets.
const SOUND: f64 = 200_000.0;
/// The link is measured up to this many times the fastest stream. A picture leaves at the
/// measured rate, so this is also how much faster than it is shown.
const HEADROOM: f64 = 3.0;

/// How long a picture may wait here to be sent. Past it the link is much slower than the
/// encoder, and what waits is dropped for a whole picture to come.
const BACKLOG: Duration = Duration::from_millis(200);
/// Packets that are kept to be sent again: a second of the fastest stream.
const KEPT_PACKETS: usize = 4096;
/// How much of what is sent may be sent again.
const REPEATED: f32 = 0.3;

/// What a session with a device is made of.
#[derive(Clone, Copy, Debug)]
pub struct HostSettings<'a> {
    pub identity: &'a Identity,
    /// The device that may connect.
    pub device: Fingerprint,
    /// Where the device reaches the console: the addresses of the sockets of this session.
    pub addresses: &'a [SocketAddr],
    /// What the pictures are encoded in.
    pub codec: Codec,
    pub rates: Rates,
}

/// What comes from a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostEvent {
    /// It is there. It needs a whole picture first.
    Connected,
    /// It can show nothing before a whole picture.
    NeedsWhole,
    /// Bits of a second that the link carries for the pictures, for [`Audience`].
    ///
    /// [`Audience`]: crate::Audience
    Link(u32),
    ControllerConnected(u8, ControllerKind),
    ControllerGone(u8),
    /// What is held on a controller now.
    Controller(u8, ControllerState),
    /// The fingers on the picture now.
    Touches(Touches),
    /// HOME, on a controller or on the device itself.
    Home {
        controller: Option<u8>,
        down: bool,
    },
    /// The device asks for a pause.
    Pause,
    /// The device asks to go on.
    Resume,
}

struct Track {
    mid: Mid,
    format: Pt,
}

/// A session with one device.
pub struct Host {
    peer: Peer,
    video: Track,
    audio: Option<Track>,
    received: Receiver,
    events: VecDeque<HostEvent>,
    /// Whether the device has what the next picture refers to.
    follows: bool,
    /// Whether what waits is being sent before anything else is.
    clearing: bool,
    /// Whether the link is too weak for any picture.
    weak: bool,
    /// The time of the first picture or sound, from which the device counts.
    origin: Option<Duration>,
}

impl Session for Host {
    type Event = HostEvent;

    fn receive(&mut self, now: Instant, datagram: &Datagram) {
        self.peer.receive(now, datagram);
    }

    fn tick(&mut self, now: Instant) {
        self.peer.tick(now);
        while let Some(state) = self.received.expire(now) {
            self.events.push_back(event_of(state));
        }
        if self.clearing && self.waiting().is_none() {
            self.clearing = false;
            self.events.push_back(HostEvent::NeedsWhole);
        }
    }

    fn poll(&mut self) -> Output<Self::Event> {
        loop {
            if let Some(event) = self.events.pop_front() {
                return Output::Event(event);
            }
            match self.peer.poll() {
                Output::Send(datagram) => return Output::Send(datagram),
                Output::Event(happening) => self.handle(happening),
                Output::Wait(at) => {
                    return Output::Wait(self.received.wake().map_or(at, |wake| at.min(wake)));
                }
                Output::Over(end) => return Output::Over(end),
            }
        }
    }

    fn leave(&mut self, now: Instant, reason: Reason) {
        self.peer.leave(now, reason);
    }
}

impl Host {
    /// Answers the `offer` of a device. The session starts with the answer, which goes back to
    /// the device.
    pub fn answer(
        now: Instant,
        settings: &HostSettings<'_>,
        offer: &str,
    ) -> Result<(Self, String)> {
        let exchange = |error: &dyn ToString| Error::Exchange(error.to_string());
        if offer.len() > LONGEST_EXCHANGE {
            return Err(Error::Exchange("it is too long".to_owned()));
        }
        let offer = SdpOffer::from_sdp_string(offer).map_err(|error| exchange(&error))?;
        let mut configuration = configuration(settings.identity)
            // The device looks for the console, which only answers: whatever address the
            // device hides behind a name, its question tells.
            .set_ice_lite(true)
            .enable_bwe(Some(Bitrate::from(f64::from(settings.rates.start))))
            .set_bwe_smoothing(false)
            .set_send_buffer_video(KEPT_PACKETS);
        settings.codec.enable(configuration.codec_config());
        let mut peer = Peer::new(now, configuration, settings.device, settings.addresses)?;
        let answer = peer
            .rtc()
            .sdp_api()
            .accept_offer(offer)
            .map_err(|error| exchange(&error))?;
        let answer = answer.to_sdp_string();
        let (mut video, mut audio) = (None, None);
        // The library names them itself only once the device is there.
        for mid in answer
            .lines()
            .filter_map(|line| line.strip_prefix("a=mid:"))
        {
            let mid = Mid::from(mid);
            let rtc = peer.rtc();
            let Some(media) = rtc
                .media(mid)
                .filter(|media| media.direction().is_sending())
            else {
                continue;
            };
            let (kind, formats) = (media.kind(), media.remote_pts());
            let format = rtc.codec_config().find(|params| {
                let codec = params.spec().codec;
                let wanted = match kind {
                    MediaKind::Video => Codec::of_library(codec) == Some(settings.codec),
                    MediaKind::Audio => codec == format::Codec::Opus,
                };
                wanted && formats.contains(&params.pt())
            });
            if let Some(format) = format.map(|params| params.pt()) {
                let track = match kind {
                    MediaKind::Video => &mut video,
                    MediaKind::Audio => &mut audio,
                };
                track.get_or_insert(Track { mid, format });
            }
        }
        let video = video.ok_or(Error::Codec)?;
        let fastest = f64::from(settings.rates.ceiling) * HEADROOM;
        peer.rtc()
            .bwe()
            .set_bitrate(Bitrate::ZERO, Bitrate::from(fastest));
        if let Some(stream) = peer.rtc().direct_api().stream_tx_by_mid(video.mid, None) {
            stream.set_rtx_cache(KEPT_PACKETS, Duration::from_secs(1), Some(REPEATED));
        }
        let host = Self {
            peer,
            video,
            audio,
            received: Receiver::new(),
            events: VecDeque::new(),
            follows: false,
            clearing: false,
            weak: false,
            origin: None,
        };
        Ok((host, answer))
    }

    fn handle(&mut self, happening: Happening) {
        let event = match happening {
            Happening::Connected => HostEvent::Connected,
            Happening::Word(word) => return self.hear(word),
            Happening::State(message) => {
                let Ok((state, number)) = State::read(&message) else {
                    return self.peer.refuse();
                };
                if !self.received.take(self.peer.now(), state, number) {
                    return;
                }
                event_of(state)
            }
            // One comes by itself when the link is good again.
            Happening::Media(Event::KeyframeRequest(_)) if self.weak || self.clearing => return,
            Happening::Media(Event::KeyframeRequest(_)) => HostEvent::NeedsWhole,
            Happening::Media(Event::EgressBitrateEstimate(BweKind::Twcc { estimate, .. })) => {
                // A rate that does not fit is cut to the largest.
                HostEvent::Link((estimate.as_f64() * SHARE - SOUND).max(0.0) as u32)
            }
            Happening::Media(_) => return,
        };
        self.events.push_back(event);
    }

    fn hear(&mut self, word: Word) {
        let event = match word {
            Word::Connected(controller, kind) if self.received.connect(controller, kind) => {
                HostEvent::ControllerConnected(controller, kind)
            }
            Word::Gone(controller) if self.received.disconnect(controller) => {
                HostEvent::ControllerGone(controller)
            }
            Word::Home { controller, down }
                if controller.is_none_or(|controller| self.received.is_connected(controller)) =>
            {
                HostEvent::Home { controller, down }
            }
            Word::Pause => HostEvent::Pause,
            Word::Resume => HostEvent::Resume,
            _ => return self.peer.refuse(),
        };
        self.events.push_back(event);
    }

    /// Sends a picture, unless the device could not decode it, or the link still carries those
    /// before.
    pub fn picture(&mut self, now: Instant, picture: &Picture) {
        if !self.peer.connected() {
            return;
        }
        if self
            .waiting()
            .is_some_and(|since| now.saturating_duration_since(since) > BACKLOG)
        {
            self.clearing = true;
            self.follows = false;
        }
        if self.clearing || self.weak || !(self.follows || picture.whole) {
            return;
        }
        let time = self.since_origin(picture.time);
        let writer = self.peer.rtc().writer(self.video.mid);
        let written = writer.map(|writer| {
            writer
                // Asks a browser to show it as soon as it is decoded.
                .playout_delay(MediaTime::ZERO, MediaTime::ZERO)
                .write(self.video.format, now, time, picture.data.clone())
        });
        self.follows = matches!(written, Some(Ok(())));
    }

    /// Sends a packet of sound.
    pub fn sound(&mut self, now: Instant, sound: &Sound) {
        if !self.peer.connected() {
            return;
        }
        let time = self.since_origin(sound.time);
        if let Some(track) = &self.audio
            && let Some(writer) = self.peer.rtc().writer(track.mid)
        {
            // One that is not taken is one that is lost, which the decoder makes up for.
            let _ = writer.write(track.format, now, time, sound.data.clone());
        }
    }

    /// The time that the device is told. What comes first may be a little late.
    fn since_origin(&mut self, time: Duration) -> MediaTime {
        let origin = *self
            .origin
            .get_or_insert(time.saturating_sub(Duration::from_secs(1)));
        let time = time.saturating_sub(origin);
        MediaTime::new(time.as_micros() as u64, Frequency::MICROS)
    }

    /// Since when the first picture that waits to be sent does.
    fn waiting(&mut self) -> Option<Instant> {
        let mid = self.video.mid;
        let mut library = self.peer.rtc().direct_api();
        library
            .stream_tx_by_mid(mid, None)?
            .queue_info()?
            .first_unsent()
    }

    /// Makes a controller vibrate until the next call for it. The strengths are those of
    /// `FF_RUMBLE`.
    pub fn vibrate(&mut self, now: Instant, controller: u8, strong: u16, weak: u16) {
        if self.received.is_connected(controller) {
            self.say(
                now,
                Word::Vibrate {
                    controller,
                    strong,
                    weak,
                },
            );
        }
    }

    /// Tells the device that the game is paused.
    pub fn pause(&mut self, now: Instant) {
        self.say(now, Word::Pause);
    }

    /// Tells the device that the game goes on.
    pub fn resume(&mut self, now: Instant) {
        self.say(now, Word::Resume);
    }

    /// Tells the device whether its link is too weak for the picture, which it gets no more of
    /// until it is not.
    pub fn weak(&mut self, now: Instant, weak: bool) {
        if self.weak == weak {
            return;
        }
        self.weak = weak;
        self.follows = false;
        self.say(now, Word::Weak(weak));
        if !weak {
            self.events.push_back(HostEvent::NeedsWhole);
        }
    }

    fn say(&mut self, now: Instant, word: Word) {
        self.peer.say(now, word);
    }
}

fn event_of(state: State) -> HostEvent {
    match state {
        State::Controller(controller, state) => HostEvent::Controller(controller, state),
        State::Touches(touches) => HostEvent::Touches(touches),
    }
}
