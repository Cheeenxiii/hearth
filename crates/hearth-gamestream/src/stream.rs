//! Playing a game of a computer: its picture and its sound come here, and the controllers of
//! the console go there.

use std::sync::Arc;

use crate::Result;
use crate::hex::hex;
use crate::host::Host;
use crate::library::{Connection, Library, OpenStream};
use crate::random::random;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    H264,
    Hevc,
    Av1,
}

/// What the picture has to be.
#[derive(Clone, Debug)]
pub struct Settings {
    pub width: u16,
    pub height: u16,
    /// Pictures in a second.
    pub rate: u16,
    /// Most kilobits in a second, corrections and sound included.
    pub bit_rate: u32,
    /// Those that the console decodes. The computer takes the best that it encodes.
    pub codecs: Vec<Codec>,
    /// Parts of a picture that are decoded apart, for as many threads of the processor. One
    /// is best for a GPU.
    pub slices: u8,
}

/// Why a stream ended by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The game ended, or something closed it on the computer.
    Closed,
    /// The computer could not show anything, as with its screen off.
    NoPicture,
    /// The network, or the computer, failed: the library's code.
    Broken(i32),
}

/// What becomes of all that a computer sends. The library calls it from threads of its own,
/// which must not end the stream themselves, from before [`Stream::open`] returns on. When that
/// fails, `start` may have been called, and `end` is not.
pub trait Receiver: Send + Sync {
    /// Once, before the first picture.
    fn start(&self, codec: Codec, width: u16, height: u16);

    /// A picture as it was encoded, which is `whole` when it needs none of those before.
    /// `false` asks for a whole one, when this could not be used.
    fn picture(&self, data: Vec<u8>, whole: bool) -> bool;

    /// 5 ms of Opus in stereo, at 48 kHz, or `None` for one that was lost.
    fn sound(&self, packet: Option<&[u8]>);

    fn vibrate(&self, controller: u8, low: u16, high: u16);

    /// Whether the network carries what is sent.
    fn quality(&self, good: bool);

    fn end(&self, end: End);
}

/// The buttons that the game shows, as Sunshine knows the families of controllers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Family {
    Unknown = 0,
    Xbox = 1,
    PlayStation = 2,
    Nintendo = 3,
}

/// The buttons of a controller, by their places on that of an Xbox.
pub mod button {
    pub const UP: u32 = 0x0001;
    pub const DOWN: u32 = 0x0002;
    pub const LEFT: u32 = 0x0004;
    pub const RIGHT: u32 = 0x0008;
    pub const START: u32 = 0x0010;
    pub const SELECT: u32 = 0x0020;
    pub const LEFT_STICK: u32 = 0x0040;
    pub const RIGHT_STICK: u32 = 0x0080;
    pub const LEFT_SHOULDER: u32 = 0x0100;
    pub const RIGHT_SHOULDER: u32 = 0x0200;
    pub const SOUTH: u32 = 0x1000;
    pub const EAST: u32 = 0x2000;
    pub const WEST: u32 = 0x4000;
    pub const NORTH: u32 = 0x8000;

    pub const ALL: u32 = 0xF3FF;
}

const ANALOG_TRIGGERS: u16 = 0x01;
const RUMBLE: u16 = 0x02;

/// What a controller is, for the computer to imitate.
#[derive(Clone, Copy, Debug)]
pub struct Controller {
    pub(crate) family: Family,
    pub(crate) buttons: u32,
    pub(crate) abilities: u16,
}

impl Controller {
    pub fn new(family: Family, vibrates: bool) -> Self {
        Self {
            family,
            buttons: button::ALL,
            abilities: ANALOG_TRIGGERS | if vibrates { RUMBLE } else { 0 },
        }
    }
}

/// What is held on a controller. The sticks go right and up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ControllerState {
    pub buttons: u32,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub left_stick: (i16, i16),
    pub right_stick: (i16, i16),
}

/// Most controllers that Sunshine takes.
pub const CONTROLLERS: u8 = 16;

/// A game of a computer that is played here, opened and dropped on one thread. Dropping it
/// leaves the game open there.
pub struct Stream {
    open: OpenStream,
    /// A bit for each controller that was announced.
    connected: u16,
}

impl Stream {
    /// Opens the game `number`, or goes back to it if it is open already.
    pub fn open(
        library: Arc<Library>,
        host: &Host<'_>,
        number: u32,
        settings: &Settings,
        receiver: Arc<dyn Receiver>,
    ) -> Result<Self> {
        let info = host.info()?;
        let key: [u8; 16] = random()?;
        // Sunshine reads it as a signed number.
        let key_id = u32::from_ne_bytes(random()?) >> 1;
        let query = format!(
            "mode={}x{}x{}&sops=0&localAudioPlayMode=0&rikey={}&rikeyid={key_id}{}",
            settings.width,
            settings.height,
            settings.rate,
            hex(&key),
            library.launch_query()?
        );
        let session = host.play(number, info.open, &query)?;
        let open = library.stream(
            &Connection {
                address: host.address().ip(),
                version: &info.protocol.version,
                geforce_version: &info.protocol.geforce_version,
                session: &session,
                codecs: info.protocol.codecs,
                settings,
                key,
                key_id,
            },
            receiver,
        )?;
        let mut stream = Self { open, connected: 0 };
        // Those that a stream left there when it was cut.
        for number in 0..CONTROLLERS {
            stream.disconnect(number);
        }
        Ok(stream)
    }

    /// Gives the game a controller, `number` from 0, or changes what it is.
    pub fn connect(&mut self, number: u8, controller: Controller) {
        if let Some(bit) = bit(number) {
            // The computer keeps what a controller is for as long as it has it.
            self.disconnect(number);
            self.connected |= bit;
            self.open.announce(number, self.connected, controller);
        }
    }

    /// Tells what is held on a controller that the game has.
    pub fn send(&self, number: u8, state: ControllerState) {
        if bit(number).is_some_and(|bit| self.connected & bit != 0) {
            self.open.send(number, self.connected, state);
        }
    }

    /// Takes a controller from the game.
    pub fn disconnect(&mut self, number: u8) {
        if let Some(bit) = bit(number) {
            self.connected &= !bit;
            // The library makes one event of two that hold the same buttons, and the second,
            // of a controller that comes back, would take the place of this one. The computer
            // ignores what a controller that leaves holds.
            let state = ControllerState {
                buttons: button::ALL,
                ..ControllerState::default()
            };
            self.open.send(number, self.connected, state);
        }
    }
}

impl Drop for Stream {
    /// Sunshine keeps the controllers of a stream that ends while its game is open.
    fn drop(&mut self) {
        for number in 0..CONTROLLERS {
            self.disconnect(number);
        }
    }
}

fn bit(number: u8) -> Option<u16> {
    1_u16.checked_shl(number.into())
}
