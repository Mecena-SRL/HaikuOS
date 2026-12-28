ENTRY(_start)
/* Tutto sotto i 64 MB: lì le tabelle (paging.rs) hanno pagine da 4 KB per W^X. */
SECTIONS
{
    . = 0x100000;
    .text : { KEEP(*(.text.boot)) *(.text .text.*) }
    . = ALIGN(4096);
    __text_end = .;
    .rodata : ALIGN(16) { *(.rodata .rodata.*) }
    . = ALIGN(4096);
    __rodata_end = .;
    .data : ALIGN(16) { *(.data .data.*) *(.got .got.plt) }
    .bss (NOLOAD) : ALIGN(4096) {
        __bss_start = .;
        *(.bss .bss.*) *(COMMON)
        __bss_end = .;
    }
    .stack (NOLOAD) : ALIGN(16) { . += 512K; __stack_top = .; }
    __end = .;
    ASSERT(__end < 64M, "kernel oltre i 64 MB")
    /DISCARD/ : { *(.eh_frame*) *(.note*) *(.comment) }
}
