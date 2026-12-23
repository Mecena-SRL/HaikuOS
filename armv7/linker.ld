/* QEMU virt (32 bit): RAM da 0x40000000, kernel a 0x40200000 come su ARM64. */
ENTRY(_start)

SECTIONS {
    . = 0x40200000;
    .text : { KEEP(*(.text.boot)) *(.text .text.*) }
    .rodata : { *(.rodata .rodata.*) }
    .data : { *(.data .data.*) }
    .bss : ALIGN(64) {
        __bss_start = .;
        *(.bss .bss.*)
        __bss_end = .;
    }
    .stack (NOLOAD) : ALIGN(16) {
        . += 0x1000;
        __und_top = .;
        . += 0x40000;
    }
    __stack_top = .;
    /DISCARD/ : { *(.eh_frame*) *(.ARM.exidx*) }
}
