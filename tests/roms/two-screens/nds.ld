/* Memory layout of the two-screen test ROM: the cartridge holds the program of
   each processor, which the console copies to main memory. Neither has
   variables that outlive a function. */
OUTPUT_ARCH(arm)
ENTRY(arm9_start)

MEMORY {
    rom  (r)   : ORIGIN = 0x00000000, LENGTH = 64K
    arm9 (rwx) : ORIGIN = 0x02000000, LENGTH = 1M
    arm7 (rwx) : ORIGIN = 0x02380000, LENGTH = 32K
}

SECTIONS {
    .header : {
        KEEP(*(.header))
        /* The engine gives a game it does not know an 8 KiB save chip, and
           none to one whose program starts before this. */
        . = 0x4000;
    } > rom

    .arm9 : {
        KEEP(*(.secure))
        *(.text.arm9_start)
        *arm9.o(.text* .rodata*)
        . = ALIGN(0x200);
    } > arm9 AT > rom

    .arm7 : {
        *(.text.arm7_start)
        *arm7.o(.text* .rodata*)
        . = ALIGN(4);
    } > arm7 AT > rom

    .bss : {
        *(.data* .bss* COMMON)
    } > arm9
    ASSERT(SIZEOF(.bss) == 0, "a variable outlives its function")

    __arm9_start = ADDR(.arm9);
    __arm9_load = LOADADDR(.arm9);
    __arm9_size = SIZEOF(.arm9);
    __arm9_stack = ORIGIN(arm9) + LENGTH(arm9);
    __arm7_start = ADDR(.arm7);
    __arm7_load = LOADADDR(.arm7);
    __arm7_size = SIZEOF(.arm7);
    __arm7_stack = ORIGIN(arm7) + LENGTH(arm7);
    __rom_size = __arm7_load + __arm7_size;

    /DISCARD/ : { *(.ARM.exidx*) *(.comment) }
}
