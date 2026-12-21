/*
 * Hearth test ROM: a Game Boy Advance program that exercises what a game
 * host must carry, with output that tests can check.
 *
 * - Picture: a band at the top of the screen changes colour every frame, and
 *   a row of squares shows which buttons are held.
 * - Sound: a continuous square wave, one octave higher while A is held.
 * - Saves: battery RAM holds a signature, the number of boots, the number of
 *   60-frame periods played, written at the end of each, and the number of
 *   button presses.
 */

#include <stdint.h>

#define REG16(address) (*(volatile uint16_t *)(address))

#define DISPCNT REG16(0x04000000)
#define VCOUNT REG16(0x04000006)
#define KEYINPUT REG16(0x04000130)
#define SOUND1CNT_L REG16(0x04000060)
#define SOUND1CNT_H REG16(0x04000062)
#define SOUND1CNT_X REG16(0x04000064)
#define SOUNDCNT_L REG16(0x04000080)
#define SOUNDCNT_H REG16(0x04000082)
#define SOUNDCNT_X REG16(0x04000084)

#define VRAM ((volatile uint16_t *)0x06000000)
#define SRAM ((volatile uint8_t *)0x0E000000)

#define SCREEN_WIDTH 240
#define SCREEN_HEIGHT 160
#define BUTTONS 10
#define BAND_HEIGHT 16
#define SQUARE 16
#define SQUARE_TOP 136

/* Mode 3: one 240x160 bitmap of 15-bit colours, background 2 on. */
#define MODE_3_BG2 0x0403

/* Sound channel 1 frequency registers for 440 Hz and 880 Hz:
   2048 - 131072 / frequency. */
#define TONE_LOW 1750
#define TONE_HIGH 1899
#define KEY_A 0x0001

/* Save-type marker for tools that scan for it; mGBA detects the battery RAM
   on the game's first access to it. */
__attribute__((used, aligned(4))) static const char save_type[] = "SRAM_V113";

static const uint8_t signature[4] = {'H', 'R', 'T', 'H'};

enum { SIGNATURE = 0, BOOTS = 4, SECONDS = 8, PRESSES = 12 };

static uint32_t sram_read32(int offset)
{
    uint32_t value = 0;
    for (int i = 0; i < 4; i++)
        value |= (uint32_t)SRAM[offset + i] << (8 * i);
    return value;
}

static void sram_write32(int offset, uint32_t value)
{
    for (int i = 0; i < 4; i++)
        SRAM[offset + i] = (uint8_t)(value >> (8 * i));
}

static int sram_signed(void)
{
    for (int i = 0; i < 4; i++)
        if (SRAM[SIGNATURE + i] != signature[i])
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

static void fill(int x, int y, int width, int height, uint16_t colour)
{
    for (int row = y; row < y + height; row++)
        for (int column = x; column < x + width; column++)
            VRAM[row * SCREEN_WIDTH + column] = colour;
}

static void start_tone(void)
{
    SOUNDCNT_X = 0x0080;    /* Sound on. */
    SOUNDCNT_L = 0x1177;    /* Channel 1 to both sides at full volume. */
    SOUNDCNT_H = 0x0002;    /* PSG channels at full volume. */
    SOUND1CNT_L = 0x0000;   /* No sweep. */
    SOUND1CNT_H = 0xF080;   /* Constant full volume, 50% duty cycle. */
    SOUND1CNT_X = 0x8000 | TONE_LOW;
}

int main(void)
{
    if (!sram_signed()) {
        sram_write32(BOOTS, 0);
        sram_write32(SECONDS, 0);
        sram_write32(PRESSES, 0);
        for (int i = 0; i < 4; i++)
            SRAM[SIGNATURE + i] = signature[i];
    }
    sram_write32(BOOTS, sram_read32(BOOTS) + 1);
    uint32_t seconds = sram_read32(SECONDS);
    uint32_t presses = sram_read32(PRESSES);

    DISPCNT = MODE_3_BG2;
    fill(0, 0, SCREEN_WIDTH, SCREEN_HEIGHT, 0x0000);
    start_tone();

    uint32_t frame = 0;
    uint16_t held_before = 0;
    uint16_t tone = TONE_LOW;
    for (;;) {
        wait_for_vblank();
        uint16_t held = ~KEYINPUT & 0x03FF;

        fill(0, 0, SCREEN_WIDTH, BAND_HEIGHT, (uint16_t)(frame & 0x7FFF));
        for (int button = 0; button < BUTTONS; button++) {
            uint16_t colour = (held >> button) & 1 ? 0x7FFF : 0x0000;
            fill(button * (SQUARE + 8) + 4, SQUARE_TOP + 4, SQUARE, SQUARE, colour);
        }

        uint16_t wanted = held & KEY_A ? TONE_HIGH : TONE_LOW;
        if (wanted != tone) {
            tone = wanted;
            SOUND1CNT_X = tone;
        }

        uint16_t pressed = held & ~held_before;
        held_before = held;
        if (pressed) {
            for (int button = 0; button < BUTTONS; button++)
                presses += (pressed >> button) & 1;
            sram_write32(PRESSES, presses);
        }

        frame++;
        if (frame % 60 == 0)
            sram_write32(SECONDS, ++seconds);
    }
}
