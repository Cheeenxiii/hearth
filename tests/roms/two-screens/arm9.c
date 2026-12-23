/*
 * Hearth two-screen test ROM, main processor: the pictures of both screens
 * and the save.
 *
 * - Upper screen: a band at the top changes colour every frame.
 * - Lower screen: a row of squares shows which buttons are held.
 * - Saves: the cartridge's save chip holds what the one-screen test ROM keeps
 *   in battery RAM: a signature, the number of boots, the number of 60-frame
 *   periods played, written at the end of each, and the number of button
 *   presses.
 */

#include "shared.h"

#define DISPCNT_UPPER REG32(0x04000000)
#define DISPCNT_LOWER REG32(0x04001000)
#define VCOUNT REG16(0x04000006)
#define AUXSPICNT REG16(0x040001A0)
#define AUXSPIDATA REG16(0x040001A2)
#define EXMEMCNT REG16(0x04000204)
#define VRAMCNT_A REG8(0x04000240)
#define VRAMCNT_C REG8(0x04000242)
#define POWCNT1 REG16(0x04000304)
#define BG3CNT_LOWER REG16(0x0400100E)
#define BG3PA_LOWER REG16(0x04001030)
#define BG3PB_LOWER REG16(0x04001032)
#define BG3PC_LOWER REG16(0x04001034)
#define BG3PD_LOWER REG16(0x04001036)
#define BG3X_LOWER REG32(0x04001038)
#define BG3Y_LOWER REG32(0x0400103C)

/* Bitmaps of 256 pixels a line, whose colours have bit 15 set. */
#define UPPER ((volatile uint16_t *)0x06800000)
#define LOWER ((volatile uint16_t *)0x06200000)
#define OPAQUE 0x8000
#define WHITE 0xFFFF
#define BLUE 0xA000

#define SCREEN_WIDTH 256
#define SCREEN_HEIGHT 192
#define BUTTONS 10
#define BAND_HEIGHT 16
#define SQUARE 16
#define SQUARE_PITCH 24
#define SQUARE_LEFT 12
#define SQUARE_TOP 88

/* Save bus: on, at 4 MHz, for the save chip, which stays selected between two
   bytes with SPI_HOLD. */
#define SPI_ON 0xA000
#define SPI_HOLD 0x0040
#define SPI_BUSY 0x0080

/* Commands of the save chip, and the status bit of a write in progress. */
enum { WRITE = 2, READ = 3, STATUS = 5, ALLOW_WRITE = 6 };
#define WRITING 0x01

static const uint8_t signature[4] = {'H', 'R', 'T', 'H'};

enum { SIGNATURE = 0, BOOTS = 4, SECONDS = 8, PRESSES = 12 };

static uint8_t spi(uint8_t byte, int last)
{
    AUXSPICNT = last ? SPI_ON : SPI_ON | SPI_HOLD;
    AUXSPIDATA = byte;
    while (AUXSPICNT & SPI_BUSY)
        ;
    return (uint8_t)AUXSPIDATA;
}

static void chip_address(uint8_t command, int offset)
{
    spi(command, 0);
    spi((uint8_t)(offset >> 8), 0);
    spi((uint8_t)offset, 0);
}

static void chip_read(int offset, uint8_t *bytes, int count)
{
    chip_address(READ, offset);
    for (int i = 0; i < count; i++)
        bytes[i] = spi(0, i == count - 1);
}

static void chip_write(int offset, const uint8_t *bytes, int count)
{
    uint8_t status;

    spi(ALLOW_WRITE, 1);
    chip_address(WRITE, offset);
    for (int i = 0; i < count; i++)
        spi(bytes[i], i == count - 1);
    do {
        spi(STATUS, 0);
        status = spi(0, 1);
    } while (status & WRITING);
}

static uint32_t chip_read32(int offset)
{
    uint8_t bytes[4];

    chip_read(offset, bytes, 4);
    return bytes[0] | (uint32_t)bytes[1] << 8 | (uint32_t)bytes[2] << 16 |
           (uint32_t)bytes[3] << 24;
}

static void chip_write32(int offset, uint32_t value)
{
    const uint8_t bytes[4] = {(uint8_t)value, (uint8_t)(value >> 8),
                              (uint8_t)(value >> 16), (uint8_t)(value >> 24)};

    chip_write(offset, bytes, 4);
}

static int chip_signed(void)
{
    uint8_t bytes[4];

    chip_read(SIGNATURE, bytes, 4);
    for (int i = 0; i < 4; i++)
        if (bytes[i] != signature[i])
            return 0;
    return 1;
}

static void wait_for_vblank(void)
{
    while (VCOUNT >= SCREEN_HEIGHT)
        ;
    while (VCOUNT < SCREEN_HEIGHT)
        ;
}

static void fill(volatile uint16_t *screen, int x, int y, int width, int height,
                 uint16_t colour)
{
    for (int row = y; row < y + height; row++)
        for (int column = x; column < x + width; column++)
            screen[row * SCREEN_WIDTH + column] = colour;
}

static void light_screens(void)
{
    POWCNT1 = 0x8203;       /* Both screens and their engines on, A above. */
    VRAMCNT_A = 0x80;       /* Bank A: written by the processor. */
    VRAMCNT_C = 0x84;       /* Bank C: the lower screen's background. */
    fill(UPPER, 0, 0, SCREEN_WIDTH, SCREEN_HEIGHT, OPAQUE);
    fill(LOWER, 0, 0, SCREEN_WIDTH, SCREEN_HEIGHT, BLUE);

    DISPCNT_UPPER = 0x00020000;     /* Bank A as it is. */
    BG3CNT_LOWER = 0x4084;          /* A 256x256 bitmap of 15-bit colours. */
    BG3PA_LOWER = 0x0100;           /* Neither scaled nor moved. */
    BG3PB_LOWER = 0;
    BG3PC_LOWER = 0;
    BG3PD_LOWER = 0x0100;
    BG3X_LOWER = 0;
    BG3Y_LOWER = 0;
    DISPCNT_LOWER = 0x00010805;     /* Mode 5, background 3 on. */
}

__attribute__((noreturn)) void arm9_main(void)
{
    EXMEMCNT = 0xE080;      /* This processor owns the save chip's bus. */

    if (!chip_signed()) {
        chip_write32(BOOTS, 0);
        chip_write32(SECONDS, 0);
        chip_write32(PRESSES, 0);
        chip_write(SIGNATURE, signature, 4);
    }
    chip_write32(BOOTS, chip_read32(BOOTS) + 1);
    uint32_t seconds = chip_read32(SECONDS);
    uint32_t presses = chip_read32(PRESSES);

    light_screens();

    uint32_t frame = 0;
    uint32_t next_second = 60;
    uint16_t held_before = 0;
    for (;;) {
        wait_for_vblank();
        uint16_t held = ~KEYINPUT & KEYS;

        fill(UPPER, 0, 0, SCREEN_WIDTH, BAND_HEIGHT, (uint16_t)(frame | OPAQUE));
        for (int button = 0; button < BUTTONS; button++)
            fill(LOWER, button * SQUARE_PITCH + SQUARE_LEFT, SQUARE_TOP, SQUARE, SQUARE,
                 (held >> button) & 1 ? WHITE : BLUE);

        uint16_t pressed = held & ~held_before;
        held_before = held;
        if (pressed) {
            for (int button = 0; button < BUTTONS; button++)
                presses += (pressed >> button) & 1;
            chip_write32(PRESSES, presses);
        }

        frame++;
        if (frame == next_second) {
            next_second += 60;
            chip_write32(SECONDS, ++seconds);
        }
    }
}
