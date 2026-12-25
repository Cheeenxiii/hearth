//! What a player holds and hears: each core run in this process with the
//! buttons of its engine manifest, and a game that plays a tone and writes the
//! controllers it reads into its battery RAM. The controller is a sequence of
//! evdev events through the host's own mapping, so the tests need no device.

use anyhow::{Context as _, ensure};
use clap::ValueEnum as _;
use evdev::{AbsInfo, AbsoluteAxisCode, AttributeSet, EventType, InputEvent, KeyCode};
use hearth_games::{GameButton, Position};
use hearth_test_sega_8_bit::System;

use crate::games::{self, GameBoy, GameBoyBoard, Region};
use crate::input::layout::{Button, Layout, Side};
use crate::input::pad::{FaceCodes, Mapper};
use crate::libretro::{Controller, Memory};
use crate::machine::Machine;
use crate::multitap::Multitaps;
use crate::touch::Stylus;
use crate::{
    BLASTEM, Core, GEARSYSTEM, GEARSYSTEM_GAME_GEAR, MELONDS_DS, MESEN, MESEN_S, MGBA, SAMEBOY,
    SAMEBOY_COLOR, SERIAL, core_directory, manifest, manifest_values,
};
use crate::{n3ds, nds, psp};

/// Frames for the game to start, its sound included. A Game Boy first shows the
/// logo of the cartridge for about two seconds.
const START_FRAMES: usize = 180;
/// Frames for a change of the controller to reach the game's battery RAM.
const REACTION_FRAMES: usize = 6;
/// The end of a stick's travel, which reports -32768 to 32767.
const PUSHED: i32 = 32767;

/// The right stick, pushed by parts of its travel.
pub fn right_stick(x: f32, y: f32) -> [InputEvent; 2] {
    let axis = |axis: AbsoluteAxisCode, part: f32| {
        let value = (part * PUSHED as f32) as i32;
        InputEvent::new(EventType::ABSOLUTE.0, axis.0, value)
    };
    [
        axis(AbsoluteAxisCode::ABS_RX, x),
        axis(AbsoluteAxisCode::ABS_RY, y),
    ]
}

/// A trigger reports 0 to 255.
const TRIGGER_MAX: i32 = 255;

/// A console, as the game written for it sees its controllers.
struct Console {
    core: &'static Core,
    file_name: &'static str,
    rom: fn(Region) -> Vec<u8>,
    /// The buttons the game reads for player `port`, from its battery RAM.
    buttons: fn(ram: &[u8], port: usize) -> u32,
    players: usize,
    /// The buttons that the console has once, for the first player.
    first_player_only: u32,
    /// The game whose adapter the players' controllers are on.
    multitap: Option<Listed>,
    /// The marks on the console's own controller, and the buttons they press.
    marks: &'static [(GameButton, u32)],
    /// Every control of the player's controller but the right stick, and the
    /// buttons it presses.
    controls: &'static [(Control, u32)],
}

/// The SHA-1 of a game that the core's `multitaps.toml` names.
type Listed = &'static str;

/// A control of the player's controller.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Control {
    Key(KeyCode),
    /// An axis moved to a value; at rest it is 0.
    Axis(AbsoluteAxisCode, i32),
}

impl Control {
    pub fn event(self, pressed: bool) -> InputEvent {
        match self {
            Control::Key(key) => InputEvent::new(EventType::KEY.0, key.code(), pressed.into()),
            Control::Axis(axis, value) => InputEvent::new(
                EventType::ABSOLUTE.0,
                axis.0,
                if pressed { value } else { 0 },
            ),
        }
    }
}

pub const SOUTH: Control = Control::Key(KeyCode::BTN_SOUTH);
pub const EAST: Control = Control::Key(KeyCode::BTN_EAST);
// The codes of the left and top buttons on an Xbox controller.
pub const WEST: Control = Control::Key(KeyCode::BTN_NORTH);
pub const NORTH: Control = Control::Key(KeyCode::BTN_WEST);
pub const L1: Control = Control::Key(KeyCode::BTN_TL);
pub const R1: Control = Control::Key(KeyCode::BTN_TR);
pub const L2: Control = Control::Axis(AbsoluteAxisCode::ABS_Z, TRIGGER_MAX);
pub const R2: Control = Control::Axis(AbsoluteAxisCode::ABS_RZ, TRIGGER_MAX);
pub const L3: Control = Control::Key(KeyCode::BTN_THUMBL);
pub const R3: Control = Control::Key(KeyCode::BTN_THUMBR);
pub const SELECT: Control = Control::Key(KeyCode::BTN_SELECT);
pub const START: Control = Control::Key(KeyCode::BTN_START);
pub const UP: Control = Control::Axis(AbsoluteAxisCode::ABS_HAT0Y, -1);
pub const DOWN: Control = Control::Axis(AbsoluteAxisCode::ABS_HAT0Y, 1);
pub const LEFT: Control = Control::Axis(AbsoluteAxisCode::ABS_HAT0X, -1);
pub const RIGHT: Control = Control::Axis(AbsoluteAxisCode::ABS_HAT0X, 1);
pub const STICK_UP: Control = Control::Axis(AbsoluteAxisCode::ABS_Y, -PUSHED);
pub const STICK_DOWN: Control = Control::Axis(AbsoluteAxisCode::ABS_Y, PUSHED);
pub const STICK_LEFT: Control = Control::Axis(AbsoluteAxisCode::ABS_X, -PUSHED);
pub const STICK_RIGHT: Control = Control::Axis(AbsoluteAxisCode::ABS_X, PUSHED);
pub const RIGHT_STICK_UP: Control = Control::Axis(AbsoluteAxisCode::ABS_RY, -PUSHED);
pub const RIGHT_STICK_DOWN: Control = Control::Axis(AbsoluteAxisCode::ABS_RY, PUSHED);
pub const RIGHT_STICK_LEFT: Control = Control::Axis(AbsoluteAxisCode::ABS_RX, -PUSHED);
pub const RIGHT_STICK_RIGHT: Control = Control::Axis(AbsoluteAxisCode::ABS_RX, PUSHED);

/// The game shifts the controller's bits in as they come: A, B, Select, Start,
/// up, down, left, right.
const NES: Console = Console {
    core: &MESEN,
    file_name: "game.nes",
    rom: nes,
    buttons: |ram, port| ram[port].into(),
    players: 2,
    first_player_only: 0,
    multitap: None,
    marks: &[
        (GameButton::A, 0x80),
        (GameButton::B, 0x40),
        (GameButton::Select, 0x20),
        (GameButton::Start, 0x10),
    ],
    controls: &[
        (EAST, 0x80),
        (SOUTH, 0x40),
        (WEST, 0),
        (NORTH, 0),
        (SELECT, 0x20),
        (START, 0x10),
        (UP, 0x08),
        (DOWN, 0x04),
        (LEFT, 0x02),
        (RIGHT, 0x01),
        (L1, 0),
        (R1, 0),
        (L2, 0),
        (R2, 0),
        (L3, 0),
        (R3, 0),
        (STICK_UP, 0x08),
        (STICK_DOWN, 0x04),
        (STICK_LEFT, 0x02),
        (STICK_RIGHT, 0x01),
    ],
};

/// The same game, whose header asks for the adapter for four controllers.
const NES_FOUR_PLAYERS: Console = Console {
    rom: nes_four_players,
    players: 4,
    ..NES
};

/// As the NES, with two bytes: B, Y, Select, Start, up, down, left, right, then
/// A, X, L, R and the controller's four identification bits, all 0.
const SNES: Console = Console {
    core: &MESEN_S,
    file_name: "game.sfc",
    rom: snes,
    buttons: |ram, port| u16::from_be_bytes([ram[2 * port], ram[2 * port + 1]]).into(),
    players: 2,
    first_player_only: 0,
    multitap: None,
    marks: &[
        (GameButton::B, 0x8000),
        (GameButton::Y, 0x4000),
        (GameButton::Select, 0x2000),
        (GameButton::Start, 0x1000),
        (GameButton::A, 0x0080),
        (GameButton::X, 0x0040),
        (GameButton::L, 0x0020),
        (GameButton::R, 0x0010),
    ],
    controls: &[
        (SOUTH, 0x8000),
        (WEST, 0x4000),
        (SELECT, 0x2000),
        (START, 0x1000),
        (UP, 0x0800),
        (DOWN, 0x0400),
        (LEFT, 0x0200),
        (RIGHT, 0x0100),
        (EAST, 0x0080),
        (NORTH, 0x0040),
        (L1, 0x0020),
        (R1, 0x0010),
        (L2, 0),
        (R2, 0),
        (L3, 0),
        (R3, 0),
        (STICK_UP, 0x0800),
        (STICK_DOWN, 0x0400),
        (STICK_LEFT, 0x0200),
        (STICK_RIGHT, 0x0100),
    ],
};

/// The bits of the `KEYINPUT` register, inverted: A, B, Select, Start, right,
/// left, up, down, R, L from bit 0.
const GBA: Console = Console {
    core: &MGBA,
    file_name: "game.gba",
    rom: |_| gba(),
    buttons: |ram, _| u32::from(u16::from_le_bytes([ram[0], ram[1]])) & 0x3FF,
    players: 1,
    first_player_only: 0,
    multitap: None,
    marks: &[
        (GameButton::A, 0x001),
        (GameButton::B, 0x002),
        (GameButton::Select, 0x004),
        (GameButton::Start, 0x008),
        (GameButton::R, 0x100),
        (GameButton::L, 0x200),
    ],
    controls: &[
        (EAST, 0x001),
        (SOUTH, 0x002),
        (SELECT, 0x004),
        (START, 0x008),
        (RIGHT, 0x010),
        (LEFT, 0x020),
        (UP, 0x040),
        (DOWN, 0x080),
        (R1, 0x100),
        (L1, 0x200),
        (WEST, 0),
        (NORTH, 0),
        (L2, 0),
        (R2, 0),
        (L3, 0),
        (R3, 0),
        (STICK_RIGHT, 0x010),
        (STICK_LEFT, 0x020),
        (STICK_UP, 0x040),
        (STICK_DOWN, 0x080),
    ],
};

/// The two halves of the `P1` register, inverted: A, B, Select, Start from bit
/// 0, then right, left, up, down.
const GAME_BOY: Console = Console {
    core: &SAMEBOY,
    file_name: "game.gb",
    rom: |_| game_boy(GameBoy::Original),
    buttons: |ram, _| ram[0].into(),
    players: 1,
    first_player_only: 0,
    multitap: None,
    marks: &[
        (GameButton::A, 0x01),
        (GameButton::B, 0x02),
        (GameButton::Select, 0x04),
        (GameButton::Start, 0x08),
    ],
    controls: &[
        (EAST, 0x01),
        (SOUTH, 0x02),
        (SELECT, 0x04),
        (START, 0x08),
        (RIGHT, 0x10),
        (LEFT, 0x20),
        (UP, 0x40),
        (DOWN, 0x80),
        (WEST, 0),
        (NORTH, 0),
        (L1, 0),
        (R1, 0),
        (L2, 0),
        (R2, 0),
        (L3, 0),
        (R3, 0),
        (STICK_RIGHT, 0x10),
        (STICK_LEFT, 0x20),
        (STICK_UP, 0x40),
        (STICK_DOWN, 0x80),
    ],
};

const GAME_BOY_COLOR: Console = Console {
    core: &SAMEBOY_COLOR,
    file_name: "game.gbc",
    rom: |_| game_boy(GameBoy::Color),
    ..GAME_BOY
};

/// The three reads of a six-button controller, inverted, one per byte: C, B,
/// right, left, down, up from bit 5; Start, A in bits 5 and 4; Mode, X, Y, Z
/// from bit 3.
const MD: Console = Console {
    core: &BLASTEM,
    file_name: "game.md",
    rom: md,
    buttons: |ram, port| {
        let read = |i: usize, mask: u8| u32::from(!ram[2 * (3 * port + i) + 1] & mask);
        read(0, 0x3F) << 16 | read(1, 0x30) << 8 | read(2, 0x0F)
    },
    players: 2,
    first_player_only: 0,
    multitap: None,
    marks: &[
        (GameButton::A, 0x00_10_00),
        (GameButton::B, 0x10_00_00),
        (GameButton::C, 0x20_00_00),
        (GameButton::X, 0x00_00_04),
        (GameButton::Y, 0x00_00_02),
        (GameButton::Z, 0x00_00_01),
        (GameButton::Mode, 0x00_00_08),
        (GameButton::Start, 0x00_20_00),
    ],
    controls: &[
        (WEST, 0x00_10_00),
        (SOUTH, 0x10_00_00),
        (EAST, 0x20_00_00),
        (L1, 0x00_00_04),
        (NORTH, 0x00_00_02),
        (R1, 0x00_00_01),
        (SELECT, 0x00_00_08),
        (START, 0x00_20_00),
        (UP, 0x01_00_00),
        (DOWN, 0x02_00_00),
        (LEFT, 0x04_00_00),
        (RIGHT, 0x08_00_00),
        (L2, 0),
        (R2, 0),
        (L3, 0),
        (R3, 0),
        (STICK_UP, 0x01_00_00),
        (STICK_DOWN, 0x02_00_00),
        (STICK_LEFT, 0x04_00_00),
        (STICK_RIGHT, 0x08_00_00),
    ],
};

/// The two ports of the controllers, inverted: up, down, left, right, 1 and 2
/// from bit 0, for one player after the other, then the Reset button of the
/// console, which no control presses. Its Pause button answers to the first
/// player.
const MASTER_SYSTEM: Console = Console {
    core: &GEARSYSTEM,
    file_name: "game.sms",
    rom: |region| {
        #[rustfmt::skip]
        let pause = [
            0xF5,             // push af
            0x3E, 0x09,       // ld a, 9
            0x32, 0x00, 0xC0, // ld [$c000], a
            0xF1,             // pop af
            0xED, 0x45,       // retn
        ];
        // The button interrupts the game once, however long it is held: the
        // game shows it for eight frames.
        #[rustfmt::skip]
        let paused = [
            0x3A, 0x00, 0xC0, // ld a, [$c000]
            0xB7,             // or a
            0x28, 0x04,       // jr z, over
            0x3D,             // dec a
            0x32, 0x00, 0xC0, // ld [$c000], a
        ];
        sega_8_bit(&pause, &paused, System::MasterSystem, region)
    },
    buttons: |ram, port| {
        let pads = u32::from(u16::from_le_bytes([ram[0], ram[1]]));
        let paused = port == 0 && ram[2] != 0;
        let reset = pads >> 12 & 1;
        pads >> (6 * port) & 0x3F | u32::from(paused) << 6 | reset << 7
    },
    players: 2,
    first_player_only: 0x40,
    multitap: None,
    marks: &[
        (GameButton::One, 0x10),
        (GameButton::Two, 0x20),
        (GameButton::Pause, 0x40),
    ],
    controls: &[
        (UP, 0x01),
        (DOWN, 0x02),
        (LEFT, 0x04),
        (RIGHT, 0x08),
        (SOUTH, 0x10),
        (EAST, 0x20),
        (START, 0x40),
        (WEST, 0),
        (NORTH, 0),
        (SELECT, 0),
        (L1, 0),
        (R1, 0),
        (L2, 0),
        (R2, 0),
        (L3, 0),
        (R3, 0),
        (STICK_UP, 0x01),
        (STICK_DOWN, 0x02),
        (STICK_LEFT, 0x04),
        (STICK_RIGHT, 0x08),
    ],
};

/// The first port of the Master System, and Start in bit 7 of a port of its own.
const GAME_GEAR: Console = Console {
    core: &GEARSYSTEM_GAME_GEAR,
    file_name: "game.gg",
    rom: |region| {
        #[rustfmt::skip]
        let start = [
            0xDB, 0x00, // in a, [$00]
            0x2F,       // cpl
            0xE6, 0x80, // and $80
        ];
        sega_8_bit(&[], &start, System::GameGear, region)
    },
    players: 1,
    first_player_only: 0,
    marks: &[
        (GameButton::One, 0x10),
        (GameButton::Two, 0x20),
        (GameButton::Start, 0x40),
    ],
    ..MASTER_SYSTEM
};

/// A game that reads the five controllers of the Super Multitap: "Super
/// Bomberman 3".
const SNES_FIVE_PLAYERS: Console = Console {
    rom: snes_five_players,
    players: 5,
    multitap: Some("cf2d907848a4619b4aea0ef61526a4c44a82f905"),
    ..SNES
};

/// Two Team Players: "International Superstar Soccer Deluxe".
const MD_EIGHT_PLAYERS: Console = Console {
    rom: |region| md_game(&[team_player(0, 0), team_player(1, 4)].concat(), region),
    buttons: team_player_buttons,
    players: 8,
    multitap: Some("ccc60352b43f8c3d536267dd05a8f2c0f3b73df6"),
    ..MD
};

/// A Team Player in the first port: "NBA Action '94".
const MD_TEAM_PLAYER_FIRST: Console = Console {
    rom: |region| md_game(&[team_player(0, 0), md_controller(1, 4)].concat(), region),
    buttons: |ram, player| match player {
        4 => (MD.buttons)(ram, player),
        _ => team_player_buttons(ram, player),
    },
    players: 5,
    multitap: Some("e2b5290d656219636e2422fcf93424ae602c4d29"),
    ..MD
};

/// A Team Player in the second port: "Columns III".
const MD_TEAM_PLAYER_SECOND: Console = Console {
    rom: |region| md_game(&[md_controller(0, 0), team_player(1, 1)].concat(), region),
    buttons: |ram, player| match player {
        0 => (MD.buttons)(ram, player),
        _ => team_player_buttons(ram, player),
    },
    players: 5,
    multitap: Some("8e52a5d0adbff3b2a15f32e9299b4ffdf35f5541"),
    ..MD
};

/// "General Chaos" while it reads its first two controllers as usual, without
/// choosing one on the EA 4-Way Play.
const MD_FOUR_WAY_PLAY_UNUSED: Console = Console {
    multitap: MD_FOUR_WAY_PLAY.multitap,
    ..MD
};

/// The EA 4-Way Play: "General Chaos".
const MD_FOUR_WAY_PLAY: Console = Console {
    rom: md_four_way_play,
    players: 4,
    multitap: Some("aea1dfa67b0e583a3d367a67499948998cb92f56"),
    ..MD
};

/// The bits the two processors read, inverted: A, B, Select, Start, right, left,
/// up, down, R, L, X, Y from bit 0. Then, as they are, the lid and the
/// microphone: the player closes the console with L2 and blows with L3.
const NDS: Console = Console {
    core: &MELONDS_DS,
    file_name: "game.nds",
    rom: |_| nds::buttons_rom(),
    buttons: |ram, _| u32::from(u16::from_le_bytes([ram[0], ram[1]]) ^ 0xFFF) & 0x3FFF,
    players: 1,
    first_player_only: 0,
    multitap: None,
    marks: &[
        (GameButton::A, 0x001),
        (GameButton::B, 0x002),
        (GameButton::Select, 0x004),
        (GameButton::Start, 0x008),
        (GameButton::R, 0x100),
        (GameButton::L, 0x200),
        (GameButton::X, 0x400),
        (GameButton::Y, 0x800),
    ],
    controls: &[
        (EAST, 0x001),
        (SOUTH, 0x002),
        (SELECT, 0x004),
        (START, 0x008),
        (RIGHT, 0x010),
        (LEFT, 0x020),
        (UP, 0x040),
        (DOWN, 0x080),
        (R1, 0x100),
        (L1, 0x200),
        (NORTH, 0x400),
        (WEST, 0x800),
        (L2, 0x1000),
        (R2, 0),
        (L3, 0x2000),
        (R3, 0),
        (STICK_RIGHT, 0x010),
        (STICK_LEFT, 0x020),
        (STICK_UP, 0x040),
        (STICK_DOWN, 0x080),
    ],
};

/// The console running its game.
struct Running {
    console: &'static Console,
    machine: Machine,
}

impl Running {
    fn start(console: &'static Console, region: Region) -> anyhow::Result<Running> {
        let pads = vec![controller(console.core.name)?; console.players];
        let mut machine = Machine::load(
            console.core.name,
            console.file_name,
            (console.rom)(region),
            pads,
        )?;
        if let Some(game) = console.multitap {
            let path = core_directory(console.core.name).join("multitaps.toml");
            let multitaps = Multitaps::read(&path)?;
            let devices = multitaps.devices(game);
            ensure!(!devices.is_empty(), "{} has no {game}", path.display());
            machine.core.connect(&Controller::of_ports(devices));
        }
        machine.run(START_FRAMES)?;
        Ok(Running { console, machine })
    }

    /// The buttons the game sees held by each player.
    fn buttons(&self) -> anyhow::Result<Vec<u32>> {
        let ram = self
            .machine
            .core
            .memory(Memory::SaveRam)
            .context("the game has no battery RAM")?;
        Ok((0..self.console.players)
            .map(|port| (self.console.buttons)(ram, port))
            .collect())
    }
}

/// A controller with the layout of the core's engine manifest, in which the
/// buttons of the stylus press nothing.
pub fn controller(name: &str) -> anyhow::Result<Mapper> {
    let mut buttons = manifest_values(name, "--button")?
        .iter()
        .map(|button| button.parse::<Button>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(anyhow::Error::msg)?;
    let shares_stick = manifest_values(name, "--stylus-shares-stick")? == ["true"];
    for position in manifest_values(name, "--stylus")? {
        let position = position.parse().map_err(anyhow::Error::msg)?;
        buttons.extend(Stylus::buttons(position, shares_stick));
    }
    let stick = manifest_values(name, "--dpad-stick")?
        .first()
        .map(|side| Side::from_str(side, false))
        .transpose()
        .map_err(anyhow::Error::msg)?;
    let axis = |axis, min, max| (axis, AbsInfo::new(0, min, max, 0, 0, 0));
    Ok(Mapper::from_snapshot(
        FaceCodes::Xbox,
        Layout::new(&buttons, stick),
        &AttributeSet::new(),
        &[
            axis(AbsoluteAxisCode::ABS_X, -PUSHED - 1, PUSHED),
            axis(AbsoluteAxisCode::ABS_Y, -PUSHED - 1, PUSHED),
            axis(AbsoluteAxisCode::ABS_RX, -PUSHED - 1, PUSHED),
            axis(AbsoluteAxisCode::ABS_RY, -PUSHED - 1, PUSHED),
            axis(AbsoluteAxisCode::ABS_Z, 0, TRIGGER_MAX),
            axis(AbsoluteAxisCode::ABS_RZ, 0, TRIGGER_MAX),
        ],
    ))
}

/// The control at a position of the player's controller.
fn control_at(position: Position) -> Control {
    match position {
        Position::South => SOUTH,
        Position::East => EAST,
        Position::North => NORTH,
        Position::West => WEST,
        Position::L1 => L1,
        Position::R1 => R1,
        Position::L2 => L2,
        Position::R2 => R2,
        Position::L3 => L3,
        Position::R3 => R3,
        Position::Select => SELECT,
        Position::Start => START,
    }
}

/// The engine manifest of the core `name` places each of the `marks` of the
/// console `system` on the control that presses the same button in `controls`.
fn check_marks(
    name: &str,
    system: &str,
    marks: &[(GameButton, u32)],
    controls: &[(Control, u32)],
) -> anyhow::Result<()> {
    let engine = manifest(name)?;
    let buttons = engine
        .buttons(system.parse()?)
        .with_context(|| format!("no buttons of {system}"))?;
    let placed: Vec<_> = buttons
        .original()
        .map(|(button, position)| {
            let control = control_at(position);
            let pressed = controls.iter().find(|&&(other, _)| other == control);
            (button, pressed.map(|&(_, pressed)| pressed))
        })
        .collect();
    let mut expected: Vec<_> = marks
        .iter()
        .map(|&(button, pressed)| (button, Some(pressed)))
        .collect();
    expected.sort();
    ensure!(
        placed == expected,
        "{system}: the manifest places {placed:x?}, not {expected:x?}"
    );
    Ok(())
}

fn check_controls(console: &'static Console) -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut game = Running::start(console, Region::America)?;
    let released = vec![0; console.players];
    ensure!(
        game.buttons()? == released,
        "held at start: {:x?}",
        game.buttons()?
    );
    for port in 0..console.players {
        for &(control, pressed) in console.controls {
            game.machine.player.pads[port].apply(control.event(true));
            game.machine.run(REACTION_FRAMES)?;
            let mut expected = released.clone();
            expected[port] = match port {
                0 => pressed,
                _ => pressed & !console.first_player_only,
            };
            let seen = game.buttons()?;
            ensure!(
                seen == expected,
                "{control:?} of player {}: the game sees {seen:x?}, not {expected:x?}",
                port + 1
            );
            game.machine.player.pads[port].apply(control.event(false));
            game.machine.run(REACTION_FRAMES)?;
            ensure!(game.buttons()? == released, "{control:?} is stuck");
        }
    }
    Ok(())
}

/// The game runs at the speed of its region, and its tone is heard at the rate
/// the core announces.
fn check_speed_and_sound(
    console: &'static Console,
    region: Region,
    frames_per_second: f64,
) -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut game = Running::start(console, region)?;
    check_machine_speed_and_sound(&mut game.machine, frames_per_second)
        .with_context(|| format!("{region:?}"))
}

/// The game that `machine` runs has the speed `frames_per_second`, and its tone
/// is heard at the rate the core announces.
pub fn check_machine_speed_and_sound(
    machine: &mut Machine,
    frames_per_second: f64,
) -> anyhow::Result<()> {
    const FRAMES: usize = 120;
    let (_, timing) = machine.core.av_info();
    ensure!(
        (timing.fps - frames_per_second).abs() < 0.5,
        "{} frames per second",
        timing.fps
    );
    machine.player.sound.clear();
    machine.run(FRAMES)?;
    let sound = &machine.player.sound;
    let expected = timing.sample_rate * FRAMES as f64 / timing.fps;
    let played = (sound.len() / 2) as f64;
    ensure!(
        (played / expected - 1.0).abs() < 0.02,
        "{played} samples for {FRAMES} frames, {expected} expected"
    );
    for channel in 0..2 {
        let samples = || sound.iter().skip(channel).step_by(2).copied();
        let (low, high) = (samples().min(), samples().max());
        let swing = i32::from(high.unwrap_or(0)) - i32::from(low.unwrap_or(0));
        ensure!(swing > 1000, "channel {channel} swings by {swing}");
    }
    Ok(())
}

#[test]
fn manifests_name_the_buttons_where_games_read_them() -> anyhow::Result<()> {
    for console in [
        &NES,
        &SNES,
        &GBA,
        &GAME_BOY,
        &GAME_BOY_COLOR,
        &MD,
        &MASTER_SYSTEM,
        &GAME_GEAR,
        &NDS,
    ] {
        check_marks(
            console.core.name,
            console.core.system,
            console.marks,
            console.controls,
        )?;
    }
    let psp = psp::CONTROLS.map(|(control, buttons, _)| (control, buttons.into()));
    check_marks(psp::CORE, "psp", &psp::MARKS, &psp)?;
    check_marks(n3ds::CORE, "3ds", &n3ds::MARKS, &n3ds::CONTROLS)
}

#[test]
fn nes_controls() -> anyhow::Result<()> {
    check_controls(&NES)
}

#[test]
fn nes_controls_of_four_players() -> anyhow::Result<()> {
    check_controls(&NES_FOUR_PLAYERS)
}

#[test]
fn snes_controls() -> anyhow::Result<()> {
    check_controls(&SNES)
}

#[test]
fn snes_controls_of_five_players() -> anyhow::Result<()> {
    check_controls(&SNES_FIVE_PLAYERS)
}

#[test]
fn gba_controls() -> anyhow::Result<()> {
    check_controls(&GBA)
}

#[test]
fn game_boy_controls() -> anyhow::Result<()> {
    check_controls(&GAME_BOY)
}

#[test]
fn game_boy_color_controls() -> anyhow::Result<()> {
    check_controls(&GAME_BOY_COLOR)
}

#[test]
fn mega_drive_controls() -> anyhow::Result<()> {
    check_controls(&MD)
}

#[test]
fn mega_drive_controls_of_eight_players() -> anyhow::Result<()> {
    check_controls(&MD_EIGHT_PLAYERS)
}

#[test]
fn mega_drive_controls_with_a_team_player_in_the_first_port() -> anyhow::Result<()> {
    check_controls(&MD_TEAM_PLAYER_FIRST)
}

#[test]
fn mega_drive_controls_with_a_team_player_in_the_second_port() -> anyhow::Result<()> {
    check_controls(&MD_TEAM_PLAYER_SECOND)
}

#[test]
fn mega_drive_controls_with_a_four_way_play() -> anyhow::Result<()> {
    check_controls(&MD_FOUR_WAY_PLAY)
}

#[test]
fn mega_drive_controls_of_two_players_with_a_four_way_play() -> anyhow::Result<()> {
    check_controls(&MD_FOUR_WAY_PLAY_UNUSED)
}

#[test]
fn master_system_controls() -> anyhow::Result<()> {
    check_controls(&MASTER_SYSTEM)
}

#[test]
fn game_gear_controls() -> anyhow::Result<()> {
    check_controls(&GAME_GEAR)
}

#[test]
fn nintendo_ds_controls() -> anyhow::Result<()> {
    check_controls(&NDS)
}

#[test]
fn nes_speed_and_sound() -> anyhow::Result<()> {
    check_speed_and_sound(&NES, Region::America, 60.1)?;
    check_speed_and_sound(&NES, Region::Europe, 50.0)
}

#[test]
fn snes_speed_and_sound() -> anyhow::Result<()> {
    check_speed_and_sound(&SNES, Region::America, 60.1)?;
    check_speed_and_sound(&SNES, Region::Europe, 50.0)
}

/// The Game Boy Advance has one speed everywhere.
#[test]
fn gba_speed_and_sound() -> anyhow::Result<()> {
    check_speed_and_sound(&GBA, Region::America, 59.7)
}

/// The Game Boy has one speed everywhere.
#[test]
fn game_boy_speed_and_sound() -> anyhow::Result<()> {
    check_speed_and_sound(&GAME_BOY, Region::America, 59.7)?;
    check_speed_and_sound(&GAME_BOY_COLOR, Region::America, 59.7)
}

#[test]
fn mega_drive_speed_and_sound() -> anyhow::Result<()> {
    check_speed_and_sound(&MD, Region::America, 59.9)?;
    check_speed_and_sound(&MD, Region::Europe, 49.7)
}

#[test]
fn master_system_speed_and_sound() -> anyhow::Result<()> {
    check_speed_and_sound(&MASTER_SYSTEM, Region::America, 59.9)?;
    check_speed_and_sound(&MASTER_SYSTEM, Region::Europe, 49.7)
}

/// The Game Gear has one speed everywhere.
#[test]
fn game_gear_speed_and_sound() -> anyhow::Result<()> {
    check_speed_and_sound(&GAME_GEAR, Region::America, 59.9)
}

/// The Nintendo DS has one speed everywhere.
#[test]
fn nintendo_ds_speed_and_sound() -> anyhow::Result<()> {
    check_speed_and_sound(&NDS, Region::America, 59.8)
}

/// Tone channel 0 plays 440 Hz; the first two bytes of the battery RAM are the
/// two ports of the controllers, and the third what `third` leaves in a, once a
/// frame. `pause` runs when the Pause button is pressed.
fn sega_8_bit(pause: &[u8], third: &[u8], console: System, region: Region) -> Vec<u8> {
    const LOOP: u16 = hearth_test_sega_8_bit::ENTRY + 0x11;
    let [loop_lo, loop_hi] = LOOP.to_le_bytes();
    #[rustfmt::skip]
    let program = [
        &[0x3E, 0x08][..],         // 070 ld a, $08
        &[0x32, 0xFC, 0xFF],       // 072 ld [$fffc], a  ; the battery RAM on
        &[0x3E, 0x8E],             // 075 ld a, $8e
        &[0xD3, 0x7F],             // 077 out [$7f], a
        &[0x3E, 0x0F],             // 079 ld a, $0f
        &[0xD3, 0x7F],             // 07b out [$7f], a   ; 440 Hz
        &[0x3E, 0x90],             // 07d ld a, $90
        &[0xD3, 0x7F],             // 07f out [$7f], a   ; full volume
        &[0xDB, 0xBF],             // 081 loop: in a, [$bf]
        &[0x17],                   // 083 rla
        &[0x30, 0xFB],             // 084 jr nc, loop    ; until the picture ends
        &[0xDB, 0xDC],             // 086 in a, [$dc]
        &[0x2F],                   // 088 cpl
        &[0x32, 0x00, 0x80],       // 089 ld [$8000], a
        &[0xDB, 0xDD],             // 08c in a, [$dd]
        &[0x2F],                   // 08e cpl
        &[0x32, 0x01, 0x80],       // 08f ld [$8001], a
        third,
        &[0x32, 0x02, 0x80],       // ld [$8002], a
        &[0xC3, loop_lo, loop_hi], // jp loop
    ]
    .concat();
    games::sega_8_bit_rom(pause, &program, console, region)
}

/// Pulse channel 1 plays 440 Hz; byte `port` of the battery RAM is what the
/// controller of `port` shifts out, and byte `port + 2` what comes after it:
/// the controller of `port + 2` when the adapter for four is connected.
fn nes(region: Region) -> Vec<u8> {
    const LOOP: u16 = 0xC01B;
    let [loop_lo, loop_hi] = LOOP.to_le_bytes();
    let read = |port: u8, player: u8| {
        [
            &[0xA2, 0x08][..],          // ldx #8
            &[0xAD, 0x16 + port, 0x40], // bit: lda $4016+port
            &[0x4A],                    // lsr a
            &[0x26, 0x00],              // rol $00
            &[0xCA],                    // dex
            &[0xD0, 0xF7],              // bne bit
            &[0xA5, 0x00],              // lda $00
            &[0x8D, player, 0x60],      // sta $6000+player
        ]
        .concat()
    };
    #[rustfmt::skip]
    let program = [
        &[0x78][..],                     // c000 sei
        &[0xD8],                         // c001 cld
        &[0xA9, 0x01],                   // c002 lda #$01
        &[0x8D, 0x15, 0x40],             // c004 sta $4015     ; pulse 1 on
        &[0xA9, 0xBF],                   // c007 lda #$bf
        &[0x8D, 0x00, 0x40],             // c009 sta $4000     ; square, full volume, no end
        &[0xA9, 0x08],                   // c00c lda #$08
        &[0x8D, 0x01, 0x40],             // c00e sta $4001     ; no sweep
        &[0xA9, 0xFD],                   // c011 lda #$fd
        &[0x8D, 0x02, 0x40],             // c013 sta $4002     ; 440 Hz
        &[0xA9, 0x00],                   // c016 lda #$00
        &[0x8D, 0x03, 0x40],             // c018 sta $4003
        &[0xA9, 0x01],                   // c01b loop: lda #$01
        &[0x8D, 0x16, 0x40],             // c01d sta $4016     ; latch both controllers
        &[0xA9, 0x00],                   // c020 lda #$00
        &[0x8D, 0x16, 0x40],             // c022 sta $4016
        &read(0, 0),
        &read(0, 2),
        &read(1, 1),
        &read(1, 3),
        &[0x4C, loop_lo, loop_hi],       // jmp loop
    ]
    .concat();
    games::nes_rom(&program, region)
}

/// The game with a NES 2.0 header, which names the controllers it is made for.
fn nes_four_players(region: Region) -> Vec<u8> {
    let mut rom = nes(region);
    rom[7] |= 0x08; // NES 2.0
    rom[10] = 0x70; // 8 KiB of battery-backed RAM
    rom[12] = u8::from(region == Region::Europe);
    rom[15] = 0x02; // the NES adapter for four controllers
    rom
}

/// What the sound processor of the Super NES runs, loaded at $0200 by its boot
/// program: a directory of one sample, the sample (a square wave of 16 points,
/// looped) and code that plays it at 500 Hz.
fn snes_sound_program() -> Vec<u8> {
    const SAMPLE: u8 = 0x04;
    let mut program = vec![SAMPLE, 0x02, SAMPLE, 0x02];
    program.extend([0xB3, 0x77, 0x77, 0x77, 0x77, 0x99, 0x99, 0x99, 0x99]);
    debug_assert_eq!(program.len(), usize::from(SNES_SOUND_ENTRY));
    for (register, value) in [
        (0x6C, 0x20), // FLG: sound on, no echo writes
        (0x5D, 0x02), // DIR: the directory is at $0200
        (0x0C, 0x7F), // main volume, left and right
        (0x1C, 0x7F),
        (0x2D, 0x00), // no pitch modulation, noise or echo
        (0x3D, 0x00),
        (0x4D, 0x00),
        (0x00, 0x7F), // voice 0: volume, left and right
        (0x01, 0x7F),
        (0x02, 0x00), // pitch: a quarter of 32 kHz
        (0x03, 0x04),
        (0x04, 0x00), // sample 0
        (0x05, 0x00), // no envelope: a fixed gain
        (0x07, 0x7F),
        (0x5C, 0x00), // no key off
        (0x4C, 0x01), // key on
    ] {
        program.extend([0x8F, register, 0xF2]); // mov $f2, #register
        program.extend([0x8F, value, 0xF3]); // mov $f3, #value
    }
    program.extend([0x2F, 0xFE]); // spin: bra spin
    program
}

/// Low byte of the address of the sound processor's code, on page $02.
const SNES_SOUND_ENTRY: u8 = 0x0D;

/// Bytes `2 * port` and `2 * port + 1` of the battery RAM are what the
/// controller of `port` shifts out.
fn snes(region: Region) -> Vec<u8> {
    let read = |port: u8| {
        let byte = |offset: u8| {
            [
                &[0xA2, 0x08][..],                      // ldx #8
                &[0xAD, 0x16 + port, 0x40],             // bit: lda $4016+port
                &[0x4A],                                // lsr a
                &[0x26, 0x00],                          // rol $00
                &[0xCA],                                // dex
                &[0xD0, 0xF7],                          // bne bit
                &[0xA5, 0x00],                          // lda $00
                &[0x8F, 2 * port + offset, 0x00, 0x70], // sta $700000+2*port+offset
            ]
            .concat()
        };
        [byte(0), byte(1)].concat()
    };
    let controllers = [&SNES_LATCH[..], &read(0), &read(1)].concat();
    snes_game(&controllers, region)
}

/// Latches the controllers.
const SNES_LATCH: [u8; 8] = [
    0xA9, 0x01, // lda #$01
    0x8D, 0x16, 0x40, // sta $4016
    0x9C, 0x16, 0x40, // stz $4016
];

/// The same battery RAM for five controllers: the first in its port, and the
/// others on the Super Multitap in the second, which shifts out two at a time,
/// chosen by bit 7 of $4201.
fn snes_five_players(region: Region) -> Vec<u8> {
    // Bytes 2 * first and 2 * second of the direct page, and those after them,
    // are what the two data lines of a port shift out.
    let read = |register: u8, first: u8, second: u8| {
        [
            &[0xA2, 0x10][..],       // ldx #16
            &[0xAD, register, 0x40], // bit: lda $40<register>
            &[0x4A],                 // lsr a
            &[0x26, 2 * first + 1],  // rol 2*first+1
            &[0x26, 2 * first],      // rol 2*first
            &[0x4A],                 // lsr a
            &[0x26, 2 * second + 1], // rol 2*second+1
            &[0x26, 2 * second],     // rol 2*second
            &[0xCA],                 // dex
            &[0xD0, 0xF0],           // bne bit
        ]
        .concat()
    };
    const UNUSED: u8 = 5;
    let controllers = [
        &[0xA9, 0xFF][..],   // lda #$ff
        &[0x8D, 0x01, 0x42], // sta $4201     ; players 2 and 3
        &SNES_LATCH,
        &read(0x16, 0, UNUSED),
        &read(0x17, 1, 2),
        &[0x9C, 0x01, 0x42], // stz $4201     ; players 4 and 5
        &read(0x17, 3, 4),
        &[0xA2, 0x09],             // ldx #9
        &[0xB5, 0x00],             // copy: lda $00,x
        &[0x9F, 0x00, 0x00, 0x70], // sta $700000,x
        &[0xCA],                   // dex
        &[0x10, 0xF7],             // bpl copy
    ]
    .concat();
    snes_game(&controllers, region)
}

/// A game that plays the tone, then runs `controllers` again and again.
fn snes_game(controllers: &[u8], region: Region) -> Vec<u8> {
    let sound = snes_sound_program();
    let sound_len = sound.len() as u8;
    // The branch back spans the loop and its own three bytes.
    let [back_lo, back_hi] = (controllers.len() as u16 + 3).wrapping_neg().to_le_bytes();
    let code = |sound_at: u16| {
        let [sound_lo, sound_hi] = sound_at.to_le_bytes();
        [
            &[0x78][..],                 // sei
            &[0x18],                     // clc
            &[0xFB],                     // xce           ; native mode, 8-bit registers
            &[0xAD, 0x40, 0x21],         // ready: lda $2140
            &[0xC9, 0xAA],               // cmp #$aa      ; the sound processor's boot program
            &[0xD0, 0xF9],               // bne ready
            &[0xA9, 0x00],               // lda #$00
            &[0x8D, 0x42, 0x21],         // sta $2142     ; load at $0200
            &[0xA9, 0x02],               // lda #$02
            &[0x8D, 0x43, 0x21],         // sta $2143
            &[0x8D, 0x41, 0x21],         // sta $2141     ; not zero: load
            &[0xA9, 0xCC],               // lda #$cc
            &[0x8D, 0x40, 0x21],         // sta $2140
            &[0xCD, 0x40, 0x21],         // begun: cmp $2140
            &[0xD0, 0xFB],               // bne begun
            &[0xA2, 0x00],               // ldx #0
            &[0xBD, sound_lo, sound_hi], // send: lda sound,x
            &[0x8D, 0x41, 0x21],         // sta $2141
            &[0x8A],                     // txa
            &[0x8D, 0x40, 0x21],         // sta $2140
            &[0xCD, 0x40, 0x21],         // taken: cmp $2140
            &[0xD0, 0xFB],               // bne taken
            &[0xE8],                     // inx
            &[0xE0, sound_len],          // cpx #sound_len
            &[0xD0, 0xEC],               // bne send
            &[0xA9, SNES_SOUND_ENTRY],   // lda #entry
            &[0x8D, 0x42, 0x21],         // sta $2142     ; run at $02<entry>
            &[0x9C, 0x41, 0x21],         // stz $2141     ; zero: run
            &[0x8A],                     // txa
            &[0x1A],                     // inc a         ; skips a number: the end
            &[0x8D, 0x40, 0x21],         // sta $2140
            controllers,
            &[0x82, back_lo, back_hi], // brl controllers
        ]
        .concat()
    };
    let sound_at = 0x8000 + code(0).len() as u16;
    games::snes_rom(&[code(sound_at), sound].concat(), region)
}

/// Sound channel 1 plays 440 Hz; the first two bytes of the battery RAM are
/// the inverted `KEYINPUT` register.
fn gba() -> Vec<u8> {
    games::gba_rom(&[
        0xE3A0_0404, // mov  r0, #0x04000000   ; I/O registers
        0xE3A0_1080, // mov  r1, #0x80
        0xE1C0_18B4, // strh r1, [r0, #0x84]   ; SOUNDCNT_X: sound on
        0xE3A0_1C11, // mov  r1, #0x1100
        0xE381_1077, // orr  r1, r1, #0x77
        0xE1C0_18B0, // strh r1, [r0, #0x80]   ; SOUNDCNT_L: channel 1, both sides
        0xE3A0_1002, // mov  r1, #2
        0xE1C0_18B2, // strh r1, [r0, #0x82]   ; SOUNDCNT_H: full volume
        0xE3A0_1A0F, // mov  r1, #0xf000
        0xE381_1080, // orr  r1, r1, #0x80
        0xE1C0_16B2, // strh r1, [r0, #0x62]   ; SOUND1CNT_H: square, volume 15
        0xE3A0_1C86, // mov  r1, #0x8600
        0xE381_10D6, // orr  r1, r1, #0xd6
        0xE1C0_16B4, // strh r1, [r0, #0x64]   ; SOUND1CNT_X: 440 Hz, start
        0xE3A0_240E, // mov  r2, #0x0e000000   ; the SRAM
        0xE280_3E13, // add  r3, r0, #0x130    ; KEYINPUT
        0xE1D3_10B0, // loop: ldrh r1, [r3]
        0xE1E0_1001, // mvn  r1, r1
        0xE5C2_1000, // strb r1, [r2]
        0xE1A0_1421, // lsr  r1, r1, #8
        0xE5C2_1001, // strb r1, [r2, #1]
        0xEAFF_FFF9, // b    loop
    ])
}

/// Sound channel 1 plays 440 Hz; the first byte of the battery RAM is the
/// inverted `P1` register, the buttons in its low half and the D-pad in its
/// high one.
fn game_boy(console: GameBoy) -> Vec<u8> {
    let set = |register: u8, value: u8| [0x3E, value, 0xE0, register]; // ld a, value; ldh [register], a
    #[rustfmt::skip]
    let program = [
        &[0xF3][..],         // di
        &[0x3E, 0x0A],       // ld a, $0a
        &[0xEA, 0x00, 0x00], // ld [$0000], a  ; the battery RAM on
        &set(0x26, 0x80),    // NR52: sound on
        &set(0x25, 0x11),    // NR51: channel 1, both sides
        &set(0x24, 0x77),    // NR50: full volume
        &set(0x10, 0x00),    // NR10: no sweep
        &set(0x11, 0x80),    // NR11: square
        &set(0x12, 0xF0),    // NR12: volume 15
        &set(0x13, 0xD6),    // NR13
        &set(0x14, 0x86),    // NR14: 440 Hz, start
        &set(0x00, 0x20),    // loop: P1: the D-pad
        &[0xF0, 0x00],       // ldh a, [$ff00]
        &[0xF0, 0x00],       // ldh a, [$ff00] ; the lines have settled
        &[0x2F],             // cpl
        &[0xE6, 0x0F],       // and $0f
        &[0xCB, 0x37],       // swap a
        &[0x47],             // ld b, a
        &set(0x00, 0x10),    // P1: the buttons
        &[0xF0, 0x00],       // ldh a, [$ff00]
        &[0xF0, 0x00],       // ldh a, [$ff00]
        &[0x2F],             // cpl
        &[0xE6, 0x0F],       // and $0f
        &[0xB0],             // or b
        &[0xEA, 0x00, 0xA0], // ld [$a000], a
        &[0x18, 0xE0],       // jr loop
    ]
    .concat();
    games::game_boy_rom(&program, console, GameBoyBoard::Mbc5)
}

fn md(region: Region) -> Vec<u8> {
    md_game(&[md_controller(0, 0), md_controller(1, 1)].concat(), region)
}

/// Bytes `3 * player` to `3 * player + 2` of the battery RAM are three reads
/// of the controller of `port`: with its select line high, low, and high for
/// the fourth time, where a six-button controller gives its other buttons.
fn md_controller(port: u8, player: u8) -> Vec<u8> {
    const HIGH: [u8; 8] = [0x10, 0xBC, 0x00, 0x40, 0x4E, 0x71, 0x4E, 0x71]; // move.b #$40, (a0); nop; nop
    const LOW: [u8; 8] = [0x10, 0xBC, 0x00, 0x00, 0x4E, 0x71, 0x4E, 0x71]; // move.b #0, (a0); nop; nop
    [
        &[0x41, 0xF9, 0x00, 0xA1, 0x00, 0x03 + 2 * port][..], // lea $a10003+2*port, a0
        &HIGH,
        &[0x10, 0x10], // move.b (a0), d0
        &LOW,
        &[0x12, 0x10], // move.b (a0), d1
        &HIGH,
        &LOW,
        &HIGH,
        &LOW,
        &HIGH,
        &[0x14, 0x10],                                      // move.b (a0), d2
        &[0x43, 0xF9, 0x00, 0x20, 0x00, 0x01 + 6 * player], // lea $200001+6*player, a1
        &[0x12, 0x80],                                      // move.b d0, (a1)
        &[0x13, 0x41, 0x00, 0x02],                          // move.b d1, 2(a1)
        &[0x13, 0x42, 0x00, 0x04],                          // move.b d2, 4(a1)
    ]
    .concat()
}

/// Bytes `3 * player` and on of the battery RAM are the twelve nibbles of the
/// four six-button controllers of the Team Player in `port`: right, left, down,
/// up; Start, A, C, B; Mode, X, Y, Z. The game asks for each nibble by turning
/// the line TR over, and has it when the line TL follows.
fn team_player(port: u8, player: u8) -> Vec<u8> {
    [
        &[0x41, 0xF9, 0x00, 0xA1, 0x00, 0x03 + 2 * port][..], // lea $a10003+2*port, a0
        &[0x11, 0x7C, 0x00, 0x60, 0x00, 0x06], // move.b #$60, 6(a0)  ; drive TH and TR
        &[0x43, 0xF9, 0x00, 0x20, 0x00, 0x01 + 6 * player], // lea $200001+6*player, a1
        &[0x72, 0x20],                         // moveq #$20, d1
        &[0x10, 0x81],                         // move.b d1, (a0)     ; TH low: start
        &[0x74, 0x11],                         // moveq #17, d2
        &[0x0A, 0x01, 0x00, 0x20],             // next: eori.b #$20, d1
        &[0x10, 0x81],                         // move.b d1, (a0)
        &[0x10, 0x10],                         // wait: move.b (a0), d0
        &[0x18, 0x00],                         // move.b d0, d4
        &[0xD8, 0x04],                         // add.b d4, d4
        &[0xB3, 0x04],                         // eor.b d1, d4
        &[0x02, 0x04, 0x00, 0x20],             // andi.b #$20, d4
        &[0x66, 0xF2],                         // bne.s wait
        &[0x0C, 0x02, 0x00, 0x0C],             // cmpi.b #12, d2
        &[0x6C, 0x04],                         // bge.s skip          ; two zeros, four kinds
        &[0x12, 0xC0],                         // move.b d0, (a1)+
        &[0x52, 0x89],                         // addq.l #1, a1
        &[0x51, 0xCA, 0xFF, 0xE0],             // skip: dbra d2, next
        &[0x10, 0xBC, 0x00, 0x60],             // move.b #$60, (a0)
    ]
    .concat()
}

/// The nibbles of [`team_player`] as the buttons of [`MD`].
fn team_player_buttons(ram: &[u8], player: usize) -> u32 {
    let nibble = |i: usize| u32::from(!ram[2 * (3 * player + i) + 1] & 0x0F);
    let [directions, buttons, others] = [0, 1, 2].map(nibble);
    (buttons & 0b11) << 20 | directions << 16 | (buttons & 0b1100) << 10 | others
}

/// The second port of the 4-Way Play chooses the controller that the first one
/// reads.
fn md_four_way_play(region: Region) -> Vec<u8> {
    let choose = |player: u8| {
        let line = player << 4 | 0x0C;
        [0x13, 0xFC, 0x00, line, 0x00, 0xA1, 0x00, 0x05] // move.b #line, $a10005
    };
    let controllers =
        (0..4).flat_map(|player| [&choose(player)[..], &md_controller(0, player)].concat());
    let drive = [0x13, 0xFC, 0x00, 0x7F, 0x00, 0xA1, 0x00, 0x0B]; // move.b #$7f, $a1000b
    md_game(
        &drive.into_iter().chain(controllers).collect::<Vec<_>>(),
        region,
    )
}

/// A game that plays 440 Hz on the PSG, then runs `controllers` again and
/// again.
fn md_game(controllers: &[u8], region: Region) -> Vec<u8> {
    let controllers = [
        controllers,
        &[0x36, 0x3C, 0x30, 0x00], // move.w #$3000, d3
        &[0x51, 0xCB, 0xFF, 0xFE], // wait: dbra d3, wait ; the controllers start over
    ]
    .concat();
    // A branch counts from two bytes after its own start.
    let [back_hi, back_lo] = (controllers.len() as u16 + 2).wrapping_neg().to_be_bytes();
    let psg = |byte: u8| [0x13, 0xFC, 0x00, byte, 0x00, 0xC0, 0x00, 0x11]; // move.b #byte, $c00011
    #[rustfmt::skip]
    let program = [
        &[0x46, 0xFC, 0x27, 0x00][..],                                 // move.w #$2700, sr
        &[0x10, 0x39, 0x00, 0xA1, 0x00, 0x01],                         // move.b $a10001, d0  ; hardware version
        &[0x02, 0x00, 0x00, 0x0F],                                     // andi.b #$0f, d0
        &[0x67, 0x0A],                                                 // beq.s no_tmss
        &[0x23, 0xFC, 0x53, 0x45, 0x47, 0x41, 0x00, 0xA1, 0x40, 0x00], // move.l #'SEGA', $a14000
        &[0x13, 0xFC, 0x00, 0x01, 0x00, 0xA1, 0x30, 0xF1],             // no_tmss: move.b #1, $a130f1 ; map the SRAM
        &psg(0x8E), &psg(0x0F),                                        // channel 0: 440 Hz
        &psg(0x90),                                                    // at full volume
        &psg(0xBF), &psg(0xDF), &psg(0xFF),                            // the others silent
        &[0x13, 0xFC, 0x00, 0x40, 0x00, 0xA1, 0x00, 0x09],             // move.b #$40, $a10009 ; drive the select lines
        &[0x13, 0xFC, 0x00, 0x40, 0x00, 0xA1, 0x00, 0x0B],             // move.b #$40, $a1000b
        &controllers,                                                  // loop:
        &[0x60, 0x00, back_hi, back_lo],                               // bra loop
    ]
    .concat();
    games::md_rom(&program, region)
}
