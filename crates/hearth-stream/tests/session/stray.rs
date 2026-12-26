//! A device that speaks WebRTC as it should, and says what it wants in the channels.

use std::net::SocketAddr;
use std::time::Instant;

use anyhow::{Context, Result};
use hearth_stream::{Datagram, End, Output, Reason, Session};
use str0m::change::{SdpAnswer, SdpPendingOffer};
use str0m::channel::{ChannelConfig, ChannelId};
use str0m::config::DtlsCert;
use str0m::media::{Direction, MediaKind};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, Input, Output as LibraryOutput, Rtc, RtcConfig};

use crate::network::{Certified, GUEST};

/// A channel: its name, and the version that it names.
pub type Channel = (&'static str, &'static str);

pub struct Stray {
    rtc: Rtc,
    pending: Option<SdpPendingOffer>,
}

/// What it sees: that a channel is open, or a message.
#[derive(Debug, PartialEq, Eq)]
pub enum StrayEvent {
    Open(ChannelId, String),
    Said(Vec<u8>),
}

impl Stray {
    pub fn offer(start: Instant, own: &Certified, channels: &[Channel]) -> Result<(Self, String)> {
        let mut rtc = RtcConfig::new()
            .set_dtls_cert(DtlsCert {
                certificate: own.certificate.clone(),
                private_key: own.key.clone(),
            })
            .build(start);
        rtc.add_local_candidate(Candidate::host(SocketAddr::from(GUEST), "udp")?);
        let mut changes = rtc.sdp_api();
        for kind in [MediaKind::Video, MediaKind::Audio] {
            changes.add_media(kind, Direction::RecvOnly, None, None, None);
        }
        for &(label, protocol) in channels {
            changes.add_channel_with_config(ChannelConfig {
                label: label.to_owned(),
                protocol: protocol.to_owned(),
                ..ChannelConfig::default()
            });
        }
        let (offer, pending) = changes.apply().context("nothing to offer")?;
        let pending = Some(pending);
        Ok((Self { rtc, pending }, offer.to_sdp_string()))
    }

    pub fn accept(&mut self, answer: &str) -> Result<()> {
        let pending = self.pending.take().context("it has its answer")?;
        let answer = SdpAnswer::from_sdp_string(answer)?;
        Ok(self.rtc.sdp_api().accept_answer(pending, answer)?)
    }

    pub fn say(&mut self, channel: ChannelId, binary: bool, message: &[u8]) -> Result<bool> {
        let mut channel = self.rtc.channel(channel).context("it is closed")?;
        Ok(channel.write(binary, message)?)
    }
}

impl Session for Stray {
    type Event = StrayEvent;

    fn receive(&mut self, now: Instant, datagram: &Datagram) {
        if let Ok(contents) = datagram.data.as_slice().try_into() {
            let receive = Receive {
                proto: Protocol::Udp,
                source: datagram.from,
                destination: datagram.to,
                contents,
            };
            let _ = self.rtc.handle_input(Input::Receive(now, receive));
        }
    }

    fn tick(&mut self, now: Instant) {
        let _ = self.rtc.handle_input(Input::Timeout(now));
    }

    fn poll(&mut self) -> Output<StrayEvent> {
        while self.rtc.is_alive() {
            match self.rtc.poll_output() {
                Ok(LibraryOutput::Transmit(datagram)) => {
                    return Output::Send(Datagram {
                        from: datagram.source,
                        to: datagram.destination,
                        data: datagram.contents.to_vec(),
                    });
                }
                Ok(LibraryOutput::Event(Event::ChannelOpen(id, label))) => {
                    return Output::Event(StrayEvent::Open(id, label));
                }
                Ok(LibraryOutput::Event(Event::ChannelData(message))) => {
                    return Output::Event(StrayEvent::Said(message.data));
                }
                Ok(LibraryOutput::Event(_)) | Err(_) => {}
                Ok(LibraryOutput::Timeout(until)) => return Output::Wait(until),
            }
        }
        Output::Over(End::Closed)
    }

    fn leave(&mut self, _now: Instant, _reason: Reason) {
        self.rtc.disconnect();
    }
}
