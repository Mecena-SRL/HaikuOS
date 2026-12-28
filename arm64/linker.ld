/* Linkato per QEMU virt: RAM da 0x40000000, kernel a 0x40200000; sotto, QEMU mette il device tree
   (fino a 2 MB). Altrove l'ingresso (main.rs) applica le rilocazioni di `.rela.dyn`. */
ENTRY(_start)

SECTIONS {
    . = 0x40200000;
    __image_start = .;
    .text : { KEEP(*(.text.boot)) *(.text .text.*) }
    . = ALIGN(4096);
    __text_end = .;
    .rodata : { *(.rodata .rodata.*) }
    .rela.dyn : ALIGN(8) { __rela_start = .; *(.rela.*) __rela_end = .; }
    .dynamic : { *(.dynamic) }
    .dynsym : { *(.dynsym) }
    .hash : { *(.hash) }
    .gnu.hash : { *(.gnu.hash) }
    .dynstr : { *(.dynstr) }
    . = ALIGN(4096);
    __rodata_end = .;
    .data : { *(.data .data.*) *(.got .got.*) }
    .bss : ALIGN(16) {
        __bss_start = .;
        *(.bss .bss.*)
        __bss_end = .;
    }
    .stack (NOLOAD) : ALIGN(16) {
        . += 0x400000; /* come su x86-64: la scrivania apre file e decodifica qui */
    }
    __stack_top = .;
    __image_size = __stack_top - __image_start;
    /* mmu.rs: testo e sola lettura nei primi 32 MB dell'immagine (`L3N` tabelle di pagine da 4 KB). */
    ASSERT(__rodata_end <= 0x42200000, "testo e rodata oltre i primi 32 MB: vedi mmu.rs")
    /DISCARD/ : { *(.eh_frame*) }
}
