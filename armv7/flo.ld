/* Nexus 7 2013: RAM da 0x80000000, base fastboot 0x80200000, kernel a base + 0x8000. */
ENTRY(_start)

SECTIONS {
    . = 0x80208000;
    .text : { KEEP(*(.text.boot)) *(.text .text.*) }
    .rodata : { *(.rodata .rodata.*) }
    .data : { *(.data .data.*) }
    .bss : ALIGN(16) {
        __bss_start = .;
        *(.bss .bss.*)
        __bss_end = .;
    }
    .stack (NOLOAD) : ALIGN(16) {
        . += 0x4000;
        __und_top = .;
        . += 0x4000;
    }
    __stack_top = .;
    /DISCARD/ : { *(.eh_frame*) *(.ARM.exidx*) }
}
