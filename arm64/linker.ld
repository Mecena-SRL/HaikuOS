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
        . += 0x10000;
    }
    __stack_top = .;
    __image_size = __stack_top - __image_start;
    /* mmu.rs: testo e sola lettura nei primi 16 MB dell'immagine (otto tabelle di pagine da 4 KB). */
    ASSERT(__rodata_end <= 0x41200000, "testo e rodata oltre i primi 16 MB: vedi mmu.rs")
    /DISCARD/ : { *(.eh_frame*) }
}
