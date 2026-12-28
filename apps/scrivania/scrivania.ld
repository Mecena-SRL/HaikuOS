/* La scrivania fuori dal kernel: PIE a base 0, codice e dati su pagine da 2 MB (il kernel la mappa così). */
ENTRY(_start)
PHDRS { text PT_LOAD FLAGS(5); dyn PT_DYNAMIC FLAGS(6); data PT_LOAD FLAGS(6); }
SECTIONS {
    . = 0;
    .text : { *(.text._start) *(.text .text.*) *(.rodata .rodata.*) } :text
    .rela.dyn : { *(.rela.dyn) } :text
    .dynsym : { *(.dynsym) } :text
    .gnu.hash : { *(.gnu.hash) } :text
    .hash : { *(.hash) } :text
    .dynstr : { *(.dynstr) } :text
    . = ALIGN(0x200000);
    .data : { *(.data .data.*) *(.got .got.*) } :data
    .dynamic : { *(.dynamic) } :data :dyn
    .bss (NOLOAD) : { *(.bss .bss.*) *(COMMON) } :data
    /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
