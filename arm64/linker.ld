/* QEMU virt: RAM da 0x40000000, kernel a 0x40200000: sotto, QEMU mette il device tree (fino a 2 MB). */
ENTRY(_start)

SECTIONS {
    . = 0x40200000;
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
    }
    __stack_top = .;
    /DISCARD/ : { *(.eh_frame*) }
}
