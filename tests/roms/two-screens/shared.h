/* What the two processors of the two-screen test ROM share. */

#include <stdint.h>

#define REG8(address) (*(volatile uint8_t *)(address))
#define REG16(address) (*(volatile uint16_t *)(address))
#define REG32(address) (*(volatile uint32_t *)(address))

/* Buttons of the register that both read, clear while held: A, B, Select,
   Start, right, left, up, down, R and L, from bit 0. */
#define KEYINPUT REG16(0x04000130)
#define KEYS 0x03FF
#define KEY_A 0x0001
