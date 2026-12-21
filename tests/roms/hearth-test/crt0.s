@ Entry point and cartridge header of the Hearth test ROM.

    .section .header, "ax"
    .arm
    .global _start
_start:
    b       reset
    @ The boot logo is left blank: the ROM runs only with the emulator's
    @ built-in BIOS.
    .fill   156, 1, 0
    .ascii  "HEARTH TEST "          @ Title, 12 bytes.
    .ascii  "AHTE"                  @ Game code.
    .ascii  "00"                    @ Maker code.
    .byte   0x96                    @ Fixed value.
    .byte   0x00                    @ Main unit code.
    .byte   0x00                    @ Device type.
    .fill   7, 1, 0                 @ Reserved.
    .byte   0x00                    @ Software version.
    .byte   0x00                    @ Header checksum, set by `cargo xtask test-rom`.
    .fill   2, 1, 0                 @ Reserved.

    .section .text.reset, "ax"
    .arm
reset:
    @ The BIOS starts the ROM in system mode with its stack set.
    @ Copy .data from ROM and clear .bss.
    ldr     r0, =__data_load
    ldr     r1, =__data_start
    ldr     r2, =__data_end
1:  cmp     r1, r2
    ldrlo   r3, [r0], #4
    strlo   r3, [r1], #4
    blo     1b
    ldr     r1, =__bss_start
    ldr     r2, =__bss_end
    mov     r3, #0
2:  cmp     r1, r2
    strlo   r3, [r1], #4
    blo     2b

    ldr     r0, =main
    bx      r0
