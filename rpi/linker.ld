/* Raspberry Pi 3/4 a 64 bit: il firmware (o QEMU raspi3b) carica kernel8.img a 0x80000. */
ENTRY(_start)

SECTIONS {
    . = 0x80000;
    .text : { KEEP(*(.text.boot)) *(.text .text.*) }
    .rodata : { *(.rodata .rodata.*) }
    .data : { *(.data .data.*) }
    .bss : ALIGN(16) {
        __bss_start = .;
        *(.bss .bss.*)
        __bss_end = .;
    }
    .stack (NOLOAD) : ALIGN(16) {
        . += 0x10000;
    }
    __stack_top = .;
    /DISCARD/ : { *(.eh_frame*) }
}
