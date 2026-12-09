ENTRY(_start)
/* Tutto sotto i 2 MB: la prima tabella di pagine (paging.rs) ha pagine da 4 KB per W^X. */
SECTIONS
{
    . = 0x100000;
    .text : { KEEP(*(.text.boot)) *(.text .text.*) }
    . = ALIGN(4096);
    __text_end = .;
    .rodata : ALIGN(16) { *(.rodata .rodata.*) }
    . = ALIGN(4096);
    __rodata_end = .;
    .data : ALIGN(16) { *(.data .data.*) }
    .bss (NOLOAD) : ALIGN(4096) {
        __bss_start = .;
        *(.bss .bss.*) *(COMMON)
        __bss_end = .;
    }
    .stack (NOLOAD) : ALIGN(16) { . += 64K; __stack_top = .; }
    __end = .;
    /DISCARD/ : { *(.eh_frame*) *(.note*) *(.comment) *(.got*) }
}
