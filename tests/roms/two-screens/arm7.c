/*
 * Hearth two-screen test ROM, second processor, the only one wired to the
 * sound: a continuous square wave, one octave higher while A is held.
 */

#include "shared.h"

#define POWCNT2 REG16(0x04000304)
#define SOUND8CNT REG32(0x04000480)
#define SOUND8TMR REG16(0x04000488)
#define SOUNDCNT REG16(0x04000500)
#define SOUNDBIAS REG16(0x04000504)

/* Timer of sound channel 8 for 440 Hz and 880 Hz, of whose cycles a wave takes
   eight: 65536 - 16756991 / 8 / frequency. */
#define TONE_LOW 0xED68
#define TONE_HIGH 0xF6B4

__attribute__((noreturn)) void arm7_main(void)
{
    uint16_t tone = TONE_LOW;

    POWCNT2 = 0x0001;           /* Speakers on. */
    SOUNDCNT = 0x807F;          /* Sound on at full volume. */
    SOUNDBIAS = 0x0200;
    SOUND8TMR = tone;
    SOUND8CNT = 0xE340007F;     /* A square wave, on both sides. */

    for (;;) {
        uint16_t wanted = KEYINPUT & KEY_A ? TONE_LOW : TONE_HIGH;
        if (wanted != tone) {
            tone = wanted;
            SOUND8TMR = tone;
        }
    }
}
