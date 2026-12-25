//! Test support: Master System and Game Gear games written for the tests in the machine code
//! of the Z80, the processor of both consoles.

/// A colour of the picture, in red, green and blue.
pub type Rgb = [u8; 3];

/// What a game writes at the start of the battery RAM of its cartridge.
pub const SIGNATURE: [u8; 4] = *b"HRTH";

/// Where a program goes on after the handler of the Pause button.
pub const ENTRY: u16 = 0x0070;

/// The consoles, by the code of their games sold outside Japan in the header of the
/// cartridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    MasterSystem = 4,
    GameGear = 6,
}

impl System {
    /// What [`game`] fills the picture with: on a first run, then once it finds its save.
    pub const fn colours(self) -> [Rgb; 2] {
        match self {
            Self::MasterSystem => [[0xFF, 0x00, 0x00], [0x00, 0xFF, 0x00]],
            Self::GameGear => [[0xFF, 0x00, 0x00], [0x00, 0x00, 0xFF]],
        }
    }

    /// These colours as two bytes of the palette. A colour of the Game Gear is two bytes,
    /// four bits each of blue, green and red; one of the Master System is one byte, two bits
    /// each, which is given twice.
    const fn palette(self) -> [[u8; 2]; 2] {
        match self {
            Self::MasterSystem => [[0x03; 2], [0x0C; 2]],
            Self::GameGear => [[0x0F, 0x00], [0x00, 0x0F]],
        }
    }
}

/// A cartridge of 64 KiB with battery RAM, which the program finds at $8000 once it has turned
/// it on. `pause` runs when the player presses the Pause button of a Master System, and
/// `program` is at [`ENTRY`].
pub fn rom(pause: &[u8], program: &[u8], console: System) -> Vec<u8> {
    const PAUSE: usize = 0x0066;
    const HEADER: usize = 0x7FF0;
    let [entry_lo, entry_hi] = ENTRY.to_le_bytes();
    let entry = usize::from(ENTRY);
    assert!(PAUSE + pause.len() <= entry);

    let mut rom = vec![0; 0x1_0000];
    rom[..7].copy_from_slice(&[
        0xF3, // di
        0x31, 0xF0, 0xDF, // ld sp, $dff0
        0xC3, entry_lo, entry_hi, // jp entry
    ]);
    rom[PAUSE..PAUSE + pause.len()].copy_from_slice(pause);
    rom[entry..entry + program.len()].copy_from_slice(program);
    rom[HEADER..HEADER + 8].copy_from_slice(b"TMR SEGA");
    rom[HEADER + 15] = (console as u8) << 4 | 0x0E; // 64 KiB
    rom
}

/// A game that fills the picture with a colour, writes [`SIGNATURE`] to its battery RAM, and
/// takes another colour when it finds it there.
pub fn game(console: System) -> Vec<u8> {
    const RETURN: [u8; 2] = [0xED, 0x45]; // retn
    // Address in the program.
    const SIGNATURE_AT: u16 = 0x0073;
    let [sig_lo, sig_hi] = SIGNATURE_AT.to_le_bytes();
    let [[first_lo, first_hi], [again_lo, again_hi]] = console.palette();
    #[rustfmt::skip]
    let program = [
        &[0xC3, 0x77, 0x00][..],     // 070 jp start
        &SIGNATURE[..],              // 073 signature
        &[0x3E, 0x08],               // 077 start: ld a, $08
        &[0x32, 0xFC, 0xFF],         // 079 ld [$fffc], a  ; the battery RAM on
        &[0x21, 0x00, 0x80],         // 07c ld hl, $8000
        &[0x11, sig_lo, sig_hi],     // 07f ld de, signature
        &[0x06, 0x04],               // 082 ld b, 4
        &[0x1A],                     // 084 check: ld a, [de]
        &[0xBE],                     // 085 cp [hl]
        &[0x20, 0x09],               // 086 jr nz, fresh
        &[0x13],                     // 088 inc de
        &[0x23],                     // 089 inc hl
        &[0x10, 0xF8],               // 08a djnz check
        &[0x21, again_lo, again_hi], // 08c ld hl, again   ; saved: colour B
        &[0x18, 0x0E],               // 08f jr paint
        &[0x21, sig_lo, sig_hi],     // 091 fresh: ld hl, signature
        &[0x11, 0x00, 0x80],         // 094 ld de, $8000
        &[0x01, 0x04, 0x00],         // 097 ld bc, 4
        &[0xED, 0xB0],               // 09a ldir
        &[0x21, first_lo, first_hi], // 09c ld hl, first   ; first run: colour A
        &[0xAF],                     // 09f paint: xor a
        &[0xD3, 0xBF],               // 0a0 out [$bf], a
        &[0x3E, 0xC0],               // 0a2 ld a, $c0
        &[0xD3, 0xBF],               // 0a4 out [$bf], a   ; palette address 0
        &[0x06, 0x20],               // 0a6 ld b, 32
        &[0x7D],                     // 0a8 colour: ld a, l
        &[0xD3, 0xBE],               // 0a9 out [$be], a
        &[0x7C],                     // 0ab ld a, h
        &[0xD3, 0xBE],               // 0ac out [$be], a
        &[0x10, 0xF8],               // 0ae djnz colour
        &[0x3E, 0x04],               // 0b0 ld a, $04
        &[0xD3, 0xBF],               // 0b2 out [$bf], a
        &[0x3E, 0x80],               // 0b4 ld a, $80
        &[0xD3, 0xBF],               // 0b6 out [$bf], a   ; the console's own picture mode
        &[0x3E, 0x40],               // 0b8 ld a, $40
        &[0xD3, 0xBF],               // 0ba out [$bf], a
        &[0x3E, 0x81],               // 0bc ld a, $81
        &[0xD3, 0xBF],               // 0be out [$bf], a   ; screen on, all of tile 0
        &[0x18, 0xFE],               // 0c0 spin: jr spin
    ]
    .concat();
    rom(&RETURN, &program, console)
}
