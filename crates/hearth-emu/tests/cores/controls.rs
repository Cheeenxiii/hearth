//! What a player holds, touches and hears: each core run in this process with
//! the buttons of its engine manifest, and a game that plays a tone and writes
//! the controllers it reads into its battery RAM. That of the Nintendo 3DS
//! plays nothing and shows what it reads on its screens. The controller is a
//! sequence of evdev events through the host's own mapping, so the tests need
//! no device.

use anyhow::{Context as _, ensure};
use evdev::{AbsInfo, AbsoluteAxisCode, AttributeSet, EventType, InputEvent, KeyCode};

use crate::games::{self, Region};
use crate::input::layout::{Button, Layout, Position};
use crate::input::pad::Mapper;
use crate::libretro::Memory;
use crate::machine::Machine;
use crate::touch::{Stylus, TouchScreen};
use crate::video::layout::Rect;
use crate::video::split::Split;
use crate::{BLASTEM, MESEN, MESEN_S, MGBA, SERIAL, manifest_values, n3ds};

/// Frames for the game to start, its sound included.
const START_FRAMES: usize = 60;
/// Frames for a change of the controller to reach the game's battery RAM.
const REACTION_FRAMES: usize = 6;
/// The end of a stick's travel, which reports -32768 to 32767.
const PUSHED: i32 = 32767;

/// A trigger reports 0 to 255.
const TRIGGER_MAX: i32 = 255;

/// A console, as the game written for it sees its controllers.
struct Console {
    /// Name of the core.
    core: &'static str,
    file_name: &'static str,
    rom: fn(Region) -> Vec<u8>,
    /// Where the buttons the game reads are.
    buttons: Buttons,
    players: usize,
    /// Every control of the player's controller, and the buttons it presses.
    /// The right stick is left out for the consoles that have none.
    controls: &'static [(Control, u32)],
}

/// Where the game tells the buttons it reads.
#[derive(Clone, Copy)]
enum Buttons {
    /// In its battery RAM, for each player.
    BatteryRam(fn(ram: &[u8], port: usize) -> u32),
    /// On the screens of a Nintendo 3DS, for its one player.
    N3dsScreens,
}

/// A control of the player's controller.
#[derive(Clone, Copy, Debug)]
enum Control {
    Key(KeyCode),
    /// An axis moved to a value; at rest it is 0.
    Axis(AbsoluteAxisCode, i32),
}

impl Control {
    fn event(self, pressed: bool) -> InputEvent {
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

const SOUTH: Control = Control::Key(KeyCode::BTN_SOUTH);
const EAST: Control = Control::Key(KeyCode::BTN_EAST);
const WEST: Control = Control::Key(KeyCode::BTN_WEST);
const NORTH: Control = Control::Key(KeyCode::BTN_NORTH);
const L1: Control = Control::Key(KeyCode::BTN_TL);
const R1: Control = Control::Key(KeyCode::BTN_TR);
const L2: Control = Control::Axis(AbsoluteAxisCode::ABS_Z, TRIGGER_MAX);
const R2: Control = Control::Axis(AbsoluteAxisCode::ABS_RZ, TRIGGER_MAX);
const L3: Control = Control::Key(KeyCode::BTN_THUMBL);
const R3: Control = Control::Key(KeyCode::BTN_THUMBR);
const SELECT: Control = Control::Key(KeyCode::BTN_SELECT);
const START: Control = Control::Key(KeyCode::BTN_START);
const UP: Control = Control::Axis(AbsoluteAxisCode::ABS_HAT0Y, -1);
const DOWN: Control = Control::Axis(AbsoluteAxisCode::ABS_HAT0Y, 1);
const LEFT: Control = Control::Axis(AbsoluteAxisCode::ABS_HAT0X, -1);
const RIGHT: Control = Control::Axis(AbsoluteAxisCode::ABS_HAT0X, 1);
const STICK_UP: Control = Control::Axis(AbsoluteAxisCode::ABS_Y, -PUSHED);
const STICK_DOWN: Control = Control::Axis(AbsoluteAxisCode::ABS_Y, PUSHED);
const STICK_LEFT: Control = Control::Axis(AbsoluteAxisCode::ABS_X, -PUSHED);
const STICK_RIGHT: Control = Control::Axis(AbsoluteAxisCode::ABS_X, PUSHED);
const RIGHT_STICK_UP: Control = Control::Axis(AbsoluteAxisCode::ABS_RY, -PUSHED);
const RIGHT_STICK_DOWN: Control = Control::Axis(AbsoluteAxisCode::ABS_RY, PUSHED);
const RIGHT_STICK_LEFT: Control = Control::Axis(AbsoluteAxisCode::ABS_RX, -PUSHED);
const RIGHT_STICK_RIGHT: Control = Control::Axis(AbsoluteAxisCode::ABS_RX, PUSHED);

/// The game shifts the controller's bits in as they come: A, B, Select, Start,
/// up, down, left, right.
const NES: Console = Console {
    core: MESEN.name,
    file_name: "game.nes",
    rom: nes,
    buttons: Buttons::BatteryRam(|ram, port| ram[port].into()),
    players: 2,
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
    core: MESEN_S.name,
    file_name: "game.sfc",
    rom: snes,
    buttons: Buttons::BatteryRam(|ram, port| {
        u16::from_be_bytes([ram[2 * port], ram[2 * port + 1]]).into()
    }),
    players: 2,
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
    core: MGBA.name,
    file_name: "game.gba",
    rom: |_| gba(),
    buttons: Buttons::BatteryRam(|ram, _| u32::from(u16::from_le_bytes([ram[0], ram[1]])) & 0x3FF),
    players: 1,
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

/// The three reads of a six-button controller, inverted, one per byte: C, B,
/// right, left, down, up from bit 5; Start, A in bits 5 and 4; Mode, X, Y, Z
/// from bit 3.
const MD: Console = Console {
    core: BLASTEM.name,
    file_name: "game.md",
    rom: md,
    buttons: Buttons::BatteryRam(|ram, port| {
        let read = |i: usize, mask: u8| u32::from(!ram[2 * (3 * port + i) + 1] & mask);
        read(0, 0x3F) << 16 | read(1, 0x30) << 8 | read(2, 0x0F)
    }),
    players: 2,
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

/// The bits of [`n3ds::Picture::buttons`]. L3 comes last: it takes out the
/// stylus, which has the right stick from then on.
const N3DS: Console = Console {
    core: "azahar",
    file_name: n3ds::FILE_NAME,
    rom: |_| n3ds::cxi(),
    buttons: Buttons::N3dsScreens,
    players: 1,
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
        (L2, 0x4000),
        (R2, 0x8000),
        (RIGHT_STICK_RIGHT, 0x0100_0000),
        (RIGHT_STICK_LEFT, 0x0200_0000),
        (RIGHT_STICK_UP, 0x0400_0000),
        (RIGHT_STICK_DOWN, 0x0800_0000),
        (STICK_RIGHT, 0x1000_0000),
        (STICK_LEFT, 0x2000_0000),
        (STICK_UP, 0x4000_0000),
        (STICK_DOWN, 0x8000_0000),
        (R3, 0),
        (L3, 0),
    ],
};

/// The console running its game.
struct Running {
    console: &'static Console,
    machine: Machine,
}

impl Running {
    fn start(console: &'static Console, region: Region) -> anyhow::Result<Running> {
        let stylus = stylus_button(console.core)?;
        let mut machine = Machine::load(console.core, console.file_name, (console.rom)(region))?;
        machine.player.pads = vec![controller(console.core, stylus)?; console.players];
        machine.player.touch = touch_screen(console.core, stylus)?;
        machine.run(START_FRAMES)?;
        Ok(Running { console, machine })
    }

    /// The buttons the game sees held by each player.
    fn buttons(&self) -> anyhow::Result<Vec<u32>> {
        match self.console.buttons {
            Buttons::BatteryRam(read) => {
                let ram = self
                    .machine
                    .core
                    .memory(Memory::SaveRam)
                    .context("the game has no battery RAM")?;
                Ok((0..self.console.players)
                    .map(|port| read(ram, port))
                    .collect())
            }
            Buttons::N3dsScreens => Ok(vec![self.n3ds_picture()?.buttons]),
        }
    }

    /// What the game of the Nintendo 3DS shows.
    fn n3ds_picture(&self) -> anyhow::Result<n3ds::Picture> {
        let (width, pixels) = self.machine.picture()?;
        let (_, split) = self
            .machine
            .player
            .touch
            .as_ref()
            .context("the engine manifest names no screens")?;
        let [upper, lower] = split.regions((width, pixels.len() as u32 / width))?;
        let screen = |at: Rect| {
            let pixels = &pixels;
            move |x: u32, y: u32| pixels[((at.y + y) * width + at.x + x) as usize]
        };
        n3ds::Picture::read(screen(upper), screen(lower))
    }

    fn touch_screen(&mut self) -> anyhow::Result<&mut TouchScreen> {
        let touch = self.machine.player.touch.as_mut();
        touch
            .map(|(screen, _)| screen)
            .context("the console has no touch screen")
    }

    /// Holds or releases `control` of the first player, and lets the game see
    /// it.
    fn set(&mut self, control: Control, pressed: bool) -> anyhow::Result<()> {
        self.machine.player.pads[0].apply(control.event(pressed));
        self.machine.run(REACTION_FRAMES)
    }
}

/// The button that touches with the stylus, if the engine manifest names one.
fn stylus_button(name: &str) -> anyhow::Result<Option<Position>> {
    manifest_values(name, "--stylus")?
        .first()
        .map(|position| position.parse())
        .transpose()
        .map_err(anyhow::Error::msg)
}

/// The touch screen the engine manifest describes, if the console has one.
fn touch_screen(
    name: &str,
    stylus: Option<Position>,
) -> anyhow::Result<Option<(TouchScreen, Split)>> {
    let screens = manifest_values(name, "--screen")?
        .iter()
        .map(|screen| screen.parse::<Rect>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(anyhow::Error::msg)?;
    let shares_stick = manifest_values(name, "--stylus-shares-stick")? == ["true"];
    Ok(Split::new(&screens)?.map(|split| {
        let stylus =
            stylus.map(|button| Stylus::new(button, shares_stick, split.touch_screen().aspect));
        (TouchScreen::new(stylus), split)
    }))
}

/// A controller with the layout of the core's engine manifest.
fn controller(name: &str, stylus: Option<Position>) -> anyhow::Result<Mapper> {
    let mut buttons = manifest_values(name, "--button")?
        .iter()
        .map(|button| button.parse::<Button>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(anyhow::Error::msg)?;
    buttons.extend(stylus.map(Button::unused));
    let stick = manifest_values(name, "--stick-moves-dpad")? == ["true"];
    let axis = |axis, min, max| (axis, AbsInfo::new(0, min, max, 0, 0, 0));
    Ok(Mapper::from_snapshot(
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
            expected[port] = pressed;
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
    const FRAMES: usize = 120;
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut game = Running::start(console, region)?;
    let (_, timing) = game.machine.core.av_info();
    ensure!(
        (timing.fps - frames_per_second).abs() < 0.5,
        "{region:?}: {} frames per second",
        timing.fps
    );
    game.machine.player.sound.clear();
    game.machine.run(FRAMES)?;
    let sound = &game.machine.player.sound;
    let expected = timing.sample_rate * FRAMES as f64 / timing.fps;
    let played = (sound.len() / 2) as f64;
    ensure!(
        (played / expected - 1.0).abs() < 0.02,
        "{region:?}: {played} samples for {FRAMES} frames, {expected} expected"
    );
    for channel in 0..2 {
        let samples = || sound.iter().skip(channel).step_by(2).copied();
        let (low, high) = (samples().min(), samples().max());
        let swing = i32::from(high.unwrap_or(0)) - i32::from(low.unwrap_or(0));
        ensure!(
            swing > 1000,
            "{region:?}: channel {channel} swings by {swing}"
        );
    }
    Ok(())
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
fn gba_controls() -> anyhow::Result<()> {
    check_controls(&GBA)
}

#[test]
fn nintendo_3ds_controls() -> anyhow::Result<()> {
    check_controls(&N3DS)
}

/// The cell of the touch screen that the game shows touched, and that it sees
/// no button.
fn touched_cell(game: &Running) -> anyhow::Result<Option<(u32, u32)>> {
    let picture = game.n3ds_picture()?;
    ensure!(picture.buttons == 0, "the game sees {:x}", picture.buttons);
    Ok(picture.touched.map(n3ds::cell))
}

#[test]
fn a_finger_touches_the_nintendo_3ds_where_it_lands() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut game = Running::start(&N3DS, Region::America)?;
    ensure!(touched_cell(&game)?.is_none());
    let (width, height) = n3ds::LOWER;
    for (x, y) in [(0, 0), (319, 0), (0, 239), (319, 239), (170, 100)] {
        let at = (
            (f64::from(x) + 0.5) / f64::from(width),
            (f64::from(y) + 0.5) / f64::from(height),
        );
        game.touch_screen()?.down(0, at);
        game.machine.run(REACTION_FRAMES)?;
        let seen = touched_cell(&game)?;
        ensure!(
            seen == Some(n3ds::cell((x, y))),
            "a finger at {x}, {y} touches cell {seen:?}"
        );
        game.touch_screen()?.up(0);
        game.machine.run(REACTION_FRAMES)?;
        ensure!(touched_cell(&game)?.is_none(), "the touch is stuck");
    }
    Ok(())
}

#[test]
fn the_left_stick_button_touches_the_nintendo_3ds_with_the_stylus() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut game = Running::start(&N3DS, Region::America)?;
    // The first press takes the stylus out, in the middle of the screen, and
    // the second touches.
    let middle = n3ds::cell((n3ds::LOWER.0 / 2, n3ds::LOWER.1 / 2));
    for touched in [None, Some(middle)] {
        game.set(L3, true)?;
        ensure!(touched_cell(&game)? == touched, "not {touched:?} at {L3:?}");
        game.set(L3, false)?;
        ensure!(touched_cell(&game)?.is_none(), "the touch is stuck");
    }
    // The right stick moves it, and is not the C-stick while it is out.
    game.set(RIGHT_STICK_RIGHT, true)?;
    ensure!(touched_cell(&game)?.is_none());
    game.set(L3, true)?;
    game.set(RIGHT_STICK_RIGHT, false)?;
    let moved = touched_cell(&game)?;
    // Released before anything can fail: the core keeps a touch for the next
    // game of the process, which only a test starts.
    game.set(L3, false)?;
    ensure!(touched_cell(&game)?.is_none(), "the touch is stuck");
    ensure!(
        moved.is_some_and(|(x, y)| x > middle.0 && y == middle.1),
        "the stylus moved from cell {middle:?} to {moved:?}"
    );
    Ok(())
}

#[test]
fn mega_drive_controls() -> anyhow::Result<()> {
    check_controls(&MD)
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

#[test]
fn mega_drive_speed_and_sound() -> anyhow::Result<()> {
    check_speed_and_sound(&MD, Region::America, 59.9)?;
    check_speed_and_sound(&MD, Region::Europe, 49.7)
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
    let sound = snes_sound_program();
    let sound_len = sound.len() as u8;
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
    let controllers = [
        &[0xA9, 0x01][..],   // loop: lda #$01
        &[0x8D, 0x16, 0x40], // sta $4016     ; latch both controllers
        &[0x9C, 0x16, 0x40], // stz $4016
        &read(0),
        &read(1),
    ]
    .concat();
    // The branch back spans the loop and its own two bytes.
    let back = (controllers.len() as u8 + 2).wrapping_neg();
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
            &controllers,
            &[0x80, back], // bra loop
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

/// The PSG plays 440 Hz; bytes `3 * port` to `3 * port + 2` of the battery RAM
/// are three reads of the controller of `port`: with its select line high,
/// low, and high for the fourth time, where a six-button controller gives its
/// other buttons.
fn md(region: Region) -> Vec<u8> {
    const HIGH: [u8; 8] = [0x10, 0xBC, 0x00, 0x40, 0x4E, 0x71, 0x4E, 0x71]; // move.b #$40, (a0); nop; nop
    const LOW: [u8; 8] = [0x10, 0xBC, 0x00, 0x00, 0x4E, 0x71, 0x4E, 0x71]; // move.b #0, (a0); nop; nop
    let read = |port: u8| {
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
            &[0x14, 0x10],                                    // move.b (a0), d2
            &[0x43, 0xF9, 0x00, 0x20, 0x00, 0x01 + 6 * port], // lea $200001+6*port, a1
            &[0x12, 0x80],                                    // move.b d0, (a1)
            &[0x13, 0x41, 0x00, 0x02],                        // move.b d1, 2(a1)
            &[0x13, 0x42, 0x00, 0x04],                        // move.b d2, 4(a1)
        ]
        .concat()
    };
    let controllers = [
        &read(0)[..],
        &read(1),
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
