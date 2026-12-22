ENTRY(_start)

SECTIONS
{
    . = 0x100000;

    .text : { KEEP(*(.text.boot)) *(.text .text.*) }
    /* Pagine da 4 KB separate per W^X (paging.rs): testo RX, rodata R, il resto RW e NX. */
    . = ALIGN(4096);
    __text_end = .;
    .rodata : ALIGN(16) { *(.rodata .rodata.*) }
    . = ALIGN(4096);
    __rodata_end = .;
    .data : ALIGN(16) { *(.data .data.*) }

    .bss (NOLOAD) : ALIGN(16) {
        __bss_start = .;
        *(.bss .bss.*) *(COMMON)
        __bss_end = .;
    }

    .stack (NOLOAD) : ALIGN(16) {
        /* 1 MB: scrivania + Haiku Studio superano 256 KB (sotto c'e' la BSS). */
        . += 1024K;
        __stack_top = .;
    }

    /DISCARD/ : { *(.eh_frame*) *(.note*) *(.comment) }
}

/* Oltre non c'e' W^X (NPT in paging.rs), e nella ISO c'e' il loader. */
ASSERT(__stack_top <= 0x2C00000, "il kernel in memoria supera i 44 MB")
