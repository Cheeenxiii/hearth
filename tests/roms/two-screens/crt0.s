@ Cartridge header and entry points of the two-screen test ROM.

    .section .header, "a"
    .ascii  "HEARTH TEST\0"         @ Title, 12 bytes.
    .ascii  "AHTE"                  @ Game code.
    .ascii  "00"                    @ Maker code.
    .fill   14, 1, 0                @ Console, encryption, size and version.
    .word   __arm9_load             @ Main processor: place in the cartridge,
    .word   arm9_start              @ entry point,
    .word   __arm9_start            @ place in memory
    .word   __arm9_size             @ and size.
    .word   __arm7_load             @ Second processor: the same.
    .word   arm7_start
    .word   __arm7_start
    .word   __arm7_size
    .fill   64, 1, 0                @ Files, icon and card timings: none.
    .word   __rom_size
    .word   0x4000                  @ Size of the header.
    .fill   0xC0 - 0x88, 1, 0
    .fill   156, 1, 0               @ The boot logo is left blank, but not
    .hword  0xCF56                  @ its checksum. The console's own BIOS
                                    @ would refuse the ROM, for the logo and
                                    @ for the header's checksum, left out too.

    @ Cartridges encrypt the first 2 KiB of the main processor's program. These
    @ words say that this one is decrypted.
    .section .secure, "ax"
    .word   0xE7FFDEFF, 0xE7FFDEFF
    .fill   0x800 - 8, 1, 0

    .section .text.arm9_start, "ax"
    .arm
    .global arm9_start
arm9_start:
    ldr     sp, =__arm9_stack
    b       arm9_main
    .pool

    .section .text.arm7_start, "ax"
    .arm
    .global arm7_start
arm7_start:
    ldr     sp, =__arm7_stack
    b       arm7_main
    .pool
